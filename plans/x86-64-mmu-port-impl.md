# The x86_64-mmu port — implementation evidence log

Parent document: `plans/x86-64-mmu-port.md`. Base: `main@2f3b246`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M1 dependency arrows: `x86_64-generic` depends only on `kernel`, `system` and the third-party crates the port already used (`pic8259` 0.11, `spin` 0.10.0, `x86_64` 0.15 — the same versions as `arch/x86/x86_64/Cargo.toml`, so no new third-party dependency); the port depends on the shared crate. `xtask/arch-rules.txt` carries both arrows and `check-arch` keeps them down.
- M1 crate content: the shared crate holds only code that stays the same when user mode arrives (plan Design); CPU setup, interrupt table setup, syscall entry, context switch and first task entry stay per port because R3 changes them — a future move of `cpu.rs`/`interrupts.rs` needs the plan. The framebuffer and fonts stay in `x86_64` (plan: they have no caller).
- M1 comments ratchet: the moved files drop their baseline entries; the two `// SAFETY:` lines in `elf_arch.rs` become a `///` doc comment on `apply_relocation` linking the new `docs/rationale/elf64-relative-relocation.md` — the only comment form `check-style` allows on an item containing `unsafe`.
- M1 unsafe ratchet: `unsafe arch/x86/x86_64-generic 19` is moved code only — 17 tokens from the three files plus the 2 from the boot-info readers that left `main.rs`; the port drops 36 → 17; the total is preserved (36 = 17 + 19), no unsafe is new. The raise carries `docs/decisions/gate-baseline-unsafe-raised-2026-12-26.md`.
- M1 boot-info readers: `boot_info_memory` takes `kernel_end` as a parameter (plan: "kernel_phys_end is passed in"); the `kernel_phys_end` linker symbol stays in the port's `main.rs`, which passes `core::ptr::addr_of!(kernel_phys_end)`.
- M2 twin crate content: the twin does not copy `framebuffer.rs`/`terminal_fonts.rs` — the plan keeps them in `x86_64` ("a copy ... would give them none" — no caller) and the twin's `main.rs` drops the two detached `mod` declarations with them; the ports' live code stays identical.
- M2 twin comments: the twin's copied `cpu.rs` drops its 32 comment lines — the `comments` baseline only goes down, so a new file cannot carry them (plan Design). The rationale stays in the tree: the source `arch/x86/x86_64/src/cpu.rs` keeps its comments under the frozen baseline, and the GDT layout lives in `plans/bootloader/00-boot-abi.md` §4 and the boot.S assembly comments, which stay.
- M2 twin manifest: the twin keeps the `volatile` dependency declared-but-unused exactly as the source port does (a copy stays a copy); the `rosx-x86_64-mmu` arch-rules line mirrors the source port's allow list. Unused-dependency cleanup is not this plan's work.
- M2 twin pin: the `rom_release` pin is the twin's own measurement — the sentinel run booted the twin to the shell and measured `free 127781 KiB` (released 860 KiB); the arm pins 127781 with the standard 24 KiB slack. The x86_64 pin (127775) is untouched.
- M2 release: the twin is not added to the release assets (plan) — the CI build job uploads no artifact and the release job's `needs` list is unchanged.
- M2 by-hand runs: `by-hand-env.sh` keeps naming only x86_64/x86_32; the twin's by-hand run applied the skill's checks manually (absolute `ROSX_KERNEL_ELF`, kernel dir `rosx-mmu`, chain files verified). Extending the script is not this plan's work and would trip check-skills.
- M2 doc same-commit rule: the plan's doc list (M3: memory-models.md, AGENTS.md platform list, roadmap) does not name `docs/architecture/boot-media-and-harness.md`, but M2 falsifies its statements — the `X86_64`/`X86_32` statics enumeration, "both ports", the two-disk boot-disk list. The same-commit rule outranks the plan's silence, so M2 updates exactly those statements (chain-boot ports wording, the three statics, `target/rosx-mmu-boot-disk.img`, the twin's spec copy); the fuller platform story stays M3.

## Milestones

### M0 — pin the behaviour

No code edits: M0 characterises the base. Both gates ran on unchanged code at head `a29c76939b4f` (clean tree; the only delta over base `2f3b246` is the plan file itself).

**Unverified settled** — "that no other place chooses by port name": settled with the plan's command `grep -rn '"x86_64"' --include=*.rs xtask tests-integration arch` plus two sweeps for the names the first grep could not catch: `grep -rn '"x86_32"' ...` and `grep -rn 'X86_64\|X86_32' ...` over the same roots. The five places the plan names are confirmed. Every additional hit is triaged:

- Chooses by port name; the twin must follow it (all inside the scope M2 already lists): `Arch` and the facts statics in `arch/x86/x86-runner/src/lib.rs`, `Stage2Flavor::for_arch` (`xtask/src/boot_image.rs`), `chain_bins` (`tests-integration/src/fat_disk.rs`), `Console::for_arch` (`tests-integration/src/console/mod.rs`), the pinned free memory in `tests-integration/tests/rom_release.rs`, and the usage text in `xtask/src/main.rs` (M2 names it "usage text").
- Chooses by port name but stays as it is, by design: the default-arch accessors keep x86_64 as the default (`xtask/src/arch.rs` `x86_64()`, `integration_arch` and `split_arch` in `xtask/src/main.rs`, `DEFAULT_ARCH` in `tests-integration/src/arch.rs`); `check-isa` is x86_32-only (`xtask/src/main.rs` lines 348 and 490); `boot-test` pins the built x86_32/x86_64 disks (`xtask/src/boot_test.rs`, the twin is out of boot-test scope); the A/B judge hardcodes `ROSX_ARCH=x86_64` (`xtask/src/bench_ab.rs` line 532 — the bench TSC clock exists on x86_64 only, and the judge stays x86_64-only); `not_ported_to_x86_32()` (`tests-integration/src/arch.rs`) and the `disk_boot` legacy cases are x86_32-only; `bench_baseline.rs` gates the icount bench on x86_64; the `bench_history.rs` hits are test fixtures.
- Test pins M2 updates when it registers the twin: the name-list test in `arch/runner-registry/src/lib.rs` and the both-x86 test in `tests-integration/src/console/mod.rs` (the registry is in M2's scope).

The second half of the settle — running the suite on the twin — happens at M2, as the plan says.

**Gate**, both through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `a29c76939b4f`, 141 s, log `target/suite-logs/check.log`.
- `cargo xtask test`: PASS, exit 0, head `a29c76939b4f`, 439 s, log `target/suite-logs/test.log`; unit tests and the x86_64 QEMU integration suite all green, 0 failed.

What it proves: the base is green on x86_64 before the twin work starts, so any later failure is attributable to the port work.

**Kernel size at the plan head** — the release kernel the test run built on the clean tree, `target/rosx/release/rosx`, md5 `07ae50e65ca4750c90b5b9d1e78cc377`. Section attribution from `size -A`:

| | bytes |
|---|---|
| file | 1440976 |
| `.text` | 264190 |
| `.rodata` | 11022 |
| `.data` | 8760 |
| `.got` | 1528 |
| `.bss` | 70344 |
| `size -A` total | 355844 |

M1 records the kernel size against this baseline. No milestone of this plan touches x86_32 code, so its size is not part of this record.

### M1 — `x86_64-generic`

M0 landed as `9a29ef7e`. M1 moves `apic.rs`, `interrupt_controller.rs`, `elf_arch.rs` and the two boot-info readers into the new lib crate `arch/x86/x86_64-generic` (package `x86_64-generic`); the port switches to `x86_64_generic::` paths, `boot_info_memory` takes `kernel_end` as a parameter, and the workspace member, both dependency arrows, the `AGENTS.md` sentence and the design-review subsystem-map line land with the move. The three moved files import nothing from the port (verified before the move), so the move needs no code change beyond the paths.

**Gate**, both through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `9a29ef7eb130`, 30 s, log `target/suite-logs/m1-check.log`. DIRTY-TREE as expected: the tree carries the uncommitted M1 change; the pre-commit hook re-runs the gate on the staged content at commit.
- `cargo xtask test`: PASS, exit 0, head `9a29ef7eb130`, 364 s, log `target/suite-logs/m1-test.log`; 2832 passed, 0 failed across 134 test binaries (86 unit, 48 integration-directory), the x86_64 QEMU integration suite included (`the_built_boot_disk_boots_to_the_disk_shell ... ok`, `shell_vfs_filesystem_roundtrip ... ok`). DIRTY-TREE for the same reason.

What it proves: the move is behaviour-preserving on x86_64 — the kernel still boots the real disk to the shell and the whole suite is green with the code served from the new crate.

**Kernel size against M0** — the release kernel the test run used, `target/rosx/release/rosx`, md5 `31888764b065ee9a7ca8d44aeac2f7ed`. Section attribution from `size -A`, with the M0 column beside it:

| | M0 bytes | M1 bytes | Δ |
|---|---|---|---|
| file | 1440976 | 1443008 | +2032 |
| `.text` | 264190 | 264398 | +208 |
| `.rodata` | 11022 | 11070 | +48 |
| `.data` | 8760 | 8760 | 0 |
| `.got` | 1528 | 1616 | +88 |
| `.bss` | 70344 | 70344 | 0 |
| `size -A` total | 355844 | 356188 | +344 |

Attribution: the workspace release profile is `opt-level = 2` with no LTO, so the moved items (`cpu_supports_local_apic`, `arm_periodic_tick`, the boot-info readers) went from inlinable same-crate code to out-of-line cross-crate calls; `.text` +208 and `.got` +88 are that call overhead plus the relocated rodata strings. `.data` and `.bss` are unchanged, as a pure move must leave them. The plan asks for the record, not for a size freeze; the delta is the expected cost of the crate boundary.

### M2 — the twin

M1 landed as `0ee9e650`. M2 registers the twin port `x86_64-mmu`: the new crate `arch/x86/x86_64-mmu` (package and binary `rosx-x86_64-mmu`, kernel spec `rosx-mmu.json`, shared user spec and dir `rosx-user`), the `Arch::X86_64Mmu` variant and facts in `x86-runner`, the registry entry (RUNNERS 4 → 5), the `Stage2Flavor::for_arch` arm, the usage text, the test-harness arms (`chain_bins`, `Console::for_arch`, the registry name lists), the twin's own `rom_release` pin, the CI build and integration jobs, and the `init.cfg` equality test whose failure message points at the pre-existing `docs/todo/x86-64-ports-share-one-rom-path.md` (tracked from the plan commit; M2 does not touch it). No table code yet — that is M3.

**Unsafe records** — every added `unsafe` line of the branch against `main`, per `record-unsafe-or-baseline-raise` (the two `boot_info.rs` lines belong to M1's move; M1's commit did not carry the bullets, this record completes them):

- `arch/x86/x86_64-generic/src/boot_info.rs:6` — `kernel::platform::bootinfo::initrd` is the only unsafe boot-info API; the reader moved verbatim from the port's `main.rs` (M1).
- `arch/x86/x86_64-generic/src/boot_info.rs:15` — same for `bootinfo::usable_blocks`; moved verbatim (M1).
- `arch/x86/x86_64-mmu/src/cpu.rs:30` — MSR writes (EFER/LSTAR/STAR/SFMA) are hardware access; copied verbatim from the port's `cpu.rs`.
- `arch/x86/x86_64-mmu/src/cpu.rs:68` — `initialize_stack`: raw-pointer writes building the first task's stack frame; copied verbatim.
- `arch/x86/x86_64-mmu/src/cpu.rs:117` — `swap_context`: the `asm!` compiler barrier and the `swap_context` assembly call; copied verbatim.
- `arch/x86/x86_64-mmu/src/cpu.rs:129` — `halt()`: `asm!("hlt")`; copied verbatim.
- `arch/x86/x86_64-mmu/src/cpu.rs:138` — `unsafe extern "C"` declarations of the assembly symbols (`swap_context`, `syscall_handler_entry`); copied verbatim.
- `arch/x86/x86_64-mmu/src/cpu.rs:143` — `#[unsafe(no_mangle)]` on `syscall_handler`, the ABI entry; copied verbatim.
- `arch/x86/x86_64-mmu/src/cpu.rs:144` — `unsafe extern "C" fn syscall_handler`; copied verbatim.
- `arch/x86/x86_64-mmu/src/interrupts.rs:81` — installing the syscall-vector handler address into the IDT; copied verbatim.
- `arch/x86/x86_64-mmu/src/interrupts.rs:104` — draining the PS/2 controller at keyboard init (port `0x60` read); copied verbatim.
- `arch/x86/x86_64-mmu/src/interrupts.rs:121` — PIT port I/O (the 100 Hz frequency set); copied verbatim.
- `arch/x86/x86_64-mmu/src/interrupts.rs:146` — keyboard scancode port read; copied verbatim.
- `arch/x86/x86_64-mmu/src/main.rs:50` — `#[unsafe(no_mangle)]` on `kernel_main`, the loader's ABI entry; copied verbatim.
- `arch/x86/x86_64-mmu/src/main.rs:88` — `unsafe extern "C"` declaration of the `kernel_phys_end` linker symbol; copied verbatim.

lines with unsafe: added 15, removed 2 (the two removed are the same `match unsafe {` lines that reappear in `boot_info.rs`; the net is +13, all in the twin).

The twin's baseline raise carries `docs/decisions/gate-baseline-unsafe-raised-2026-12-26-2.md` (`unsafe arch/x86/x86_64-mmu 13`); the twin counts 4 fewer than the source port because the detached `framebuffer.rs` (4 unsafe tokens) is not copied.

**Twin kernel size at M2** — `target/rosx-mmu/release/rosx-x86_64-mmu`, md5 `672a4e23be03a47692e1beca01365e1e`, file 1443536 B. Section sizes are identical to the M1 x86_64 kernel (`.text` 264398, `.rodata` 11070, `.data` 8760, `.got` 1616, `.bss` 70344, total 356188): M2 is a pure copy, and the comment strip changes no codegen. The file size differs (1443536 vs 1443008) only in packaging metadata.

**Gate**, all three through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `0ee9e650a195`, 30 s, log `target/suite-logs/m2-check.log`. DIRTY-TREE as expected: the tree carries the uncommitted M2 change; the pre-commit hook re-runs the gate on the staged content at commit.
- `ROSX_ARCH=x86_64-mmu cargo xtask test`: PASS, exit 0, head `0ee9e650a195`, 353 s, log `target/suite-logs/m2-test-twin.log`; 2836 passed, 0 failed across 134 test binaries (86 unit, 48 integration-directory), the twin's own QEMU integration suite included (`the_built_boot_disk_boots_to_the_disk_shell ... ok`, `shell_vfs_filesystem_roundtrip ... ok`, `rom_is_released_once_after_the_boot_plan ... ok` — the twin's 127781 pin held on its own boot, boot-test 26 checkpoints 0 failures 2 skipped). DIRTY-TREE for the same reason.
- `cargo xtask test`: PASS, exit 0, head `0ee9e650a195`, 345 s, log `target/suite-logs/m2-test.log`; 2836 passed, 0 failed across 134 test binaries (86 unit, 48 integration-directory), boot-test 26 checkpoints 0 failures 2 skipped. The +4 over M1's 2832 are exactly the four new twin tests (two pinned runner vectors, the xtask init.cfg equality pin, the xtask twin-facts pin); they run under every arch because they are workspace unit tests, not boot tests. DIRTY-TREE for the same reason.

What it proves: the twin is a working port — it chain-boots its own disk to the shell on the shared ROM, releases the ROM with its own measured pin, and the registration changes (runner, registry, xtask, harness) hold the whole suite green on x86_64.

**CI note** — the PR's `Integration Tests (riscv32)` job failed once at M1 head `0ee9e650` (run 51885898997): `boot_shell_and_exit_status_share_one_session` timed out after 10 s waiting for `usage: mmio` with the guest still echoing `mmio hel` — console-timing flake on the runner. M1 touches only x86, xtask and docs, so no riscv32 path changed; the failed job was re-run and went green. No action taken.

### M3 — kernel-owned tables

M2 landed as `cb15d265`. M3 makes the twin's tables its own: a page-aligned static set of the six tables in `.bss`, filled by `fill_identity_map` from `rosx-boot-common` — the same function the chain uses, so the mappings are equal to the loader's by construction — and loaded into CR3 before `Kernel::new` with interrupts off; the port reads CR3 back and prints `[MMU] tables root=<address>`. The integration test `the_twin_reports_its_tables_root_and_the_other_ports_skip` asserts the line on `x86_64-mmu` (root non-zero and page-aligned, and `[KERNEL] Starting` proves the swap held through to scheduler start) and skips elsewhere. Docs: `docs/architecture/memory-models.md` (status + shape line), the `AGENTS.md` platform list, `plans/mmu-roadmap.md` (R1 built).

**Unsafe records** — the one added `unsafe` line of M3, per `record-unsafe-or-baseline-raise`:

- `arch/x86/x86_64-mmu/src/main.rs:51` — `install_kernel_tables`: takes the mutable address of the static table set, writes CR3 through the `x86_64` crate and reads it back; hardware access, the plan's "static tables and the CR3 load". No recovery path by design — the plan states a fault points at the switch; the read-back assertion (review fix) panics if CR3 does not hold the loaded root, and the integration test pins that the boot survives the swap. (Line 46 at the M3 commit; the review fix's doc comment shifted it.)

(The M2-recorded `main.rs:50`/`main.rs:88` lines shifted to `main.rs:75`/`main.rs:115` under the M3 code, and to `main.rs:84`/`main.rs:124` under the review fix's doc comment; they are the same copied `#[unsafe(no_mangle)]` and `unsafe extern "C"` lines.)

The baseline raise (13 → 14) carries `docs/decisions/gate-baseline-unsafe-raised-2026-12-26-3.md`.

**Decisions taken (M3)**

- The tables are a `#[repr(align(4096))]` newtype around `[[u64; ENTRIES_PER_TABLE]; TABLES_PER_SET]`, zero-initialised so the linker places them in `.bss` with 4 KiB alignment; the physical base is the virtual address minus `0xFFFF_8000_0000_0000` (the linker window offset). The code lives in the port's `main.rs` because the tables are the port's; `kernel/` keeps knowing nothing of them (the `MemoryModel` trait is untouched — R1 is the flat model on kernel-owned tables, exactly the roadmap's wording).
- `FlatMemory` never hands out the tables: they sit inside the kernel image (`.bss` below `kernel_phys_end`), and `boot_info_memory` clips the usable blocks at `kernel_end` — the same exclusion that already protects the kernel image.
- The CR3 load sits after `[KERNEL] Initializing` and before `Kernel::new`, where IF is still 0 (boot.S's `cli`; nothing enables interrupts until `Cpu::setup` inside `kernel.setup()`), satisfying the interrupt invariant without touching it. The `[MMU]` line prints after the load and the read-back, so its presence proves the swap survived both.
- The new dependency `rosx-boot-common` is a workspace crate and the plan names it ("The port depends on `rosx-boot-common` for `fill_identity_map`"); the twin's `arch-rules.txt` line gains the arrow in the same commit. No third-party dependency, so no stop-and-ask trigger fires.
- The doc updates are exactly the three the plan names. `memory-models.md`'s shape line said "Memory = paged over the x86_64 page tables (design)" for the twin; M3 makes it "flat over kernel-owned identity tables (built, R1)" — the MemoryModel stays flat (R4 brings `memory/paged`), and the old line described that later target. The roadmap's status line gains "R1 is built (2026-12-26)"; the steps table needs no row change (the table marks no built step).
- Design review (checklist §1, §4, §6, §7): the dependency arrow is plan-specified and check-arch-clean (§1); the unsafe block has no recovery path and the test pins survival (§4); the tables are one bucket — kernel image, never allocator-visible (§6); the kernel-size record below and the `[MMU]` line are the measurements (§7).

**Twin kernel size at M3** — `target/rosx-mmu/release/rosx-x86_64-mmu`, md5 `217b7a78bffcdd95a16df8e0af57f6f1`, file 1444616 B. Sections vs M2: `.text` 265070 (+672), `.rodata` 11166 (+96), `.data` 8784 (+24), `.got` 1624 (+8), `.bss` 95432 (+25088 — the 24576-byte table set plus alignment), total 382076 (+25888). The measured tables root is `0x156000` (page-aligned, inside `.bss`), printed by the integration test.

**Twin ROM re-pin** — M3's own growth (25888 B of sections plus jitter, 28 KiB measured) pushed the free count below the M2 pin minus the 24 KiB slack: the first M3 twin gate run failed `rom_is_released_once_after_the_boot_plan` with `free 127753 KiB` against the pin 127781. The same-series rule puts the re-pin in this commit: the twin's arm pins 127753 (measured, the M2 convention). The x86_64 (127775), x86_32 (128134) and riscv pins are untouched — those kernels did not change.

**Gate**, all three through the `xtask-verify` suite script, verdicts read from `target/suite-logs/` (the first twin run failed on the stale pin — see the re-pin note above; these are the runs after the fix):

- `cargo xtask check`: PASS, exit 0, head `cb15d2658d2f`, 27 s, log `target/suite-logs/m3-check.log`. DIRTY-TREE as expected: the tree carries the uncommitted M3 change; the pre-commit hook re-runs the gate on the staged content at commit.
- `ROSX_ARCH=x86_64-mmu cargo xtask test`: PASS, exit 0, head `cb15d2658d2f`, 355 s, log `target/suite-logs/m3-test-twin.log`; 2837 passed, 0 failed across 135 test binaries (86 unit, 49 integration-directory) — the twin boots on its own tables to the shell, `the_twin_reports_its_tables_root_and_the_other_ports_skip ... ok` and `rom_is_released_once_after_the_boot_plan ... ok` with the re-pinned 127753, boot-test 26 checkpoints 0 failures 2 skipped. DIRTY-TREE for the same reason.
- `cargo xtask test`: PASS, exit 0, head `cb15d2658d2f`, 348 s, log `target/suite-logs/m3-test.log`; 2837 passed, 0 failed across 135 test binaries (86 unit, 49 integration-directory; the new test skips on x86_64), boot-test 26 checkpoints 0 failures 2 skipped. DIRTY-TREE for the same reason.

What it proves: the twin's kernel replaces the loader's page tables with its own — built with the chain's `fill_identity_map`, loaded into CR3 with interrupts off — and the whole suite stays green on it; a fault in the switch would kill the boot before `[MMU]` or before `[KERNEL] Starting`, and the integration test pins both.

## V — merge evidence

`cargo xtask verify` through the `xtask-verify` suite script, on head `a4086393bd4a` (M3; not the branch's final head — the review round-2 verify on `ee775641` supersedes it, see that section): PASS, exit 0, 1250 s, verdict log `target/suite-logs/verify.log`. Clean tree (no DIRTY-TREE marker). The run covers the gate, then build + integration for every registered arch — x86_64, x86_64-mmu, x86_32, riscv64, riscv32 — then boot-test: boot-test 26 checkpoints, 0 failures, 0 skipped; the run's last line is `==> verify: gate, build, integration on every arch, and boot-test all green`.

The test totals, corrected after the review (the earlier wording called them integration tests; they are unit and integration together — `cargo xtask test` runs `cargo test --workspace`): 14185 is the total of all tests across the five arch stages (5 × 2837), 0 failed. The twin's stage decomposes into 135 test binaries: 2737 unit tests in 86 unit binaries (including the `tests-integration` lib's 118) plus 100 integration-directory tests in 49 binaries — `tests-integration`'s 44 files contribute 67, and five ordinary `tests/` files of `fs/fat`, `fs/partition` and `usrlib` contribute 33 (they run only under `--workspace`). The CI `Integration Tests (x86_64-mmu)` job runs the narrower `cargo test -p tests-integration` scope and reports 185 passed: the 67 from `tests-integration`'s 44 files plus the lib's 118 (the job's log carries 46 test-result lines — the 44, the lib, and a Doc-tests line with 0 tests).

The milestone gates above (m0–m3, per-arch) are the intermediate evidence; the verify on this head is the M3 merge evidence, and the review round-2 verify on `ee775641` is the branch's merge evidence.

## Review fixes (PR #253 review of `3e1b15e8`)

The maintainer's review raised three required findings and one question, plus an unanchored README note. All are fixed in the commit that carries this section.

**Finding 1 — the `[MMU]` test passed without the CR3 write.** The loader's root is also non-zero and page-aligned, so `Cr3::read` alone could not pin goal (C). Fixed by the reviewer's second option: `install_kernel_tables` now compares the `Cr3::read` value with the computed root and panics naming both when they differ — every boot (and therefore every test on the twin) fails if the write did not take. Verified: the twin reboots with the assertion in place, root `0x157000`.

**Finding 2 — the test counts conflated unit and integration tests.** "14185 integration tests" and the twin's "2837/0" are unit-plus-integration totals (`cargo xtask test` runs `cargo test --workspace`). The V section now carries the corrected wording and the decomposition (5 × 2837 = 14185; the twin's stage: 2737 unit + 100 integration-directory; the CI job's 185 is the `-p tests-integration` scope: 67 + 118). The PR body carries the same correction.

**Finding 3 — `by-hand-env.sh` refused `x86_64-mmu`, so `rerun-failed.sh` could not rerun a failed twin case.** Fixed by adding the twin to the scripts, the reviewer's second option: `by-hand-env.sh` gains the `x86_64|x86_64-mmu` case arm and usage text (it reads the twin's facts from `x86-runner` and exits 0 — verified), `rerun-failed.sh` its usage text, and the three doc lines quoting the usage (qemu-integration-debugging `SKILL.md`, xtask-verify `SKILL.md`, `SKILLS.md`). This supersedes the M2 decision that extending the scripts was not this plan's work: `check-skills` only verifies that paths named in `SKILL.md` exist, not script contents, so extending them trips no gate, and the review named the gap — restoring the procedure beats recording its absence in a todo.

**Question — does `install_kernel_tables` need a rationale doc comment?** Yes: checklist §4 requires a short doc comment linking `docs/rationale/<slug>.md` for each new `unsafe` item, and this is the PR's only new `unsafe` block that is not a copy or a move. Added `docs/rationale/x86-64-mmu-kernel-tables.md` (template headings) and a five-line `///` block on the function; `check-style` accepts the block under the rationale-link rule.

**README note** — the status table had no `x86_64-mmu` entry: added, one line after `x86_64`.

**Twin kernel size after the fixes** — `target/rosx-mmu/release/rosx-x86_64-mmu`, md5 `9cf4a953411158eb3b5ae5790c272033`, file 1448712 B. Sections vs the M3 record: `.text` 265198 (+128), `.rodata` 11230 (+64), `.data` 8808 (+24), `.got` 1624 (=), `.bss` 95432 (=), total 382292 (+216 — the assertion's comparison and panic string). The tables root moved to `0x157000` with the code growth. No unsafe token was added: the baseline stays 14.

**Gate after the fixes**, all three through the `xtask-verify` suite script, verdicts read from `target/suite-logs/`:

- `cargo xtask check`: PASS, exit 0, head `3e1b15e8d575`, 29 s, log `target/suite-logs/rf-check.log`. DIRTY-TREE as expected: the tree carries the uncommitted review fixes.
- `ROSX_ARCH=x86_64-mmu cargo xtask test`: PASS, exit 0, head `3e1b15e8d575`, 364 s, log `target/suite-logs/rf-test-twin.log`; 2837 passed, 0 failed — `the_twin_reports_its_tables_root_and_the_other_ports_skip ... ok` on the assertion-carrying kernel, `rom_is_released_once_after_the_boot_plan ... ok` (the pin 127753 held; the +216 B of code moved no free-KiB count).
- `cargo xtask test`: PASS, exit 0, head `3e1b15e8d575`, 356 s, log `target/suite-logs/rf-test.log`; 2837 passed, 0 failed (the new test skips on x86_64).

## Review round 2 (PR #253 review of `ee775641`)

Three comments: two required findings and one note. All fixed in the commit that carries this section.

**Finding — the rationale overclaimed what the read-back assertion reports.** A wrong root or wrong table content faults the first instruction fetch when the CR3 write lands — before the comparison runs and before the IDT exists (the twin loads its IDT in `Cpu::setup`, after `install_kernel_tables`), so the machine resets with no panic. `docs/rationale/x86-64-mmu-kernel-tables.md` now says so: "What breaks if changed" records the reset-before-`[MMU]` failure mode, and the assertion is described as reporting only the failures that leave the kernel running — a CR3 value differing from `root`, e.g. a write that did not occur. The round-1 fix itself (compare and panic) is unchanged.

**Finding — the V entry called `a4086393bd4a` the final head, but `ee775641` changes the twin kernel after it; step V requires `cargo xtask verify` on the final head, and the post-fix gates did not include it.** `cargo xtask verify` ran on head `ee775641` through the `xtask-verify` suite script — the round-2 edits in the tree at the run are docs-only (`docs/rationale/`, this log), so the code under test is exactly `ee775641`'s: PASS, exit 0, head `ee7756414777`, 1169 s, verdict log `target/suite-logs/rv-verify.log`. The run covers the gate, then build + integration for every registered arch, then boot-test: 26 checkpoints, 0 failures, 0 skipped; the test total is 14185 passed, 0 failed; the run's last line is `==> verify: gate, build, integration on every arch, and boot-test all green`. DIRTY-TREE marker as expected: the tree carried the docs-only round-2 edits, which the pre-commit hook then gated. The V entry's wording no longer calls `a4086393bd4a` the final head; this run is the branch's merge evidence.

**Note — the M2/M3 binary counts and the "build-script-generated" description do not agree with the tree.** The M2/M3 entries' "48/49 test binaries" counted only the integration-directory binaries; the same totals span 134/135 binaries. And the five targets outside `tests-integration` are ordinary `tests/` files — `fs/fat/tests/host_images.rs`, `fs/partition/tests/encode_round_trip.rs`, `fs/partition/tests/standard_tools.rs`, `usrlib/tests/handle_kind_guards.rs`, `usrlib/tests/thread_guards.rs` — not build-script output; they run only under `cargo test --workspace`, which is why the `-p tests-integration` CI job skips them. Corrected: the M1/M2/M3 entries now give the total with the split (M1 134 = 86 + 48; M2 134 = 86 + 48; M3 135 = 86 + 49 — M1 carried the same flaw the review did not name, fixed in the same series), the V section drops "build-script-generated", and the CI figure is precise: the job's 46 test-result lines are `tests-integration`'s 44 files (67 tests), the lib (118) and a Doc-tests line with 0 tests. The PR body carried the same two statements; it carries the correction.

## Review round 3 (PR #253 review of `33ec6c42`)

No required findings; two notes. Both fixed in the commit that carries this section.

**Note — the rationale's Evidence section claimed more than the boot proves.** A twin boot reaching `[KERNEL] Starting` proves only the mappings the kernel uses before that line; wrong table content for a range not touched before it could fault later. The sentence is now limited to the mappings the boot uses, and names what covers the rest: the full twin integration suite (running on these tables) and the shared `fill_identity_map`. (The reviewer noted their own round-2 comment used the same wide wording.)

**Note — the AGENTS.md toolchain notes do not name the twin's target spec.** The list of custom-target directories missed `arch/x86/x86_64-mmu/`. It now names `rosx-mmu.json`, and records that the twin's user target is x86_64's `rosx-user.json` (from `X86_64_MMU_FACTS` in `x86-runner`).

Both edits are docs-only; the code under the round-2 `verify` (`ee775641`) is unchanged, and the pre-commit hook gates this commit.

## Review round 4 (PR #253 review of `ea00589e`)

No required findings; the review confirms rounds 1–3 resolved and the tree consistent with the evidence. One note, with no changed line needed for merge: the last friction line wrote `arch/x86_64-mmu` for the twin's directory. Fixed to `arch/x86/x86_64-mmu` in the commit that carries this section (docs-only).

## Review round 5 (PR #253 review of `376b0257`)

One required finding: the M0 todo file `docs/todo/quiet-host-load-check-is-a-noop-on-gawk.md` describes a bug `main` no longer has — `6422a0f0` (#255) renamed the awk variable to `load1` and deleted two todo files for the same bug; the merge stays clean only because this file's name differs. Fixed as instructed: the file is deleted, and the part its proposed fix leaves open is rewritten as a new todo, `docs/todo/quiet-host-reads-an-awk-failure-as-quiet.md` — `quiet-host.sh` still reads an awk failure (any non-zero exit) as "not busy", so a broken load check silently degrades to the `pgrep` process checks alone; the fix is to treat an awk exit other than 0/1 as busy, or report it. Docs-only; the code under the `verify` on `ee775641` is unchanged.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | quiet-host.sh's load check died on gawk (`awk: fatal: cannot use gawk builtin 'load' as variable name`), so the test suite proceeded at load 2.18 against the 2.0 busy threshold; the suite passed anyway | ENV-TRAP | 0 rounds
M0 | first commit attempt failed in the pre-commit hook: the new todo file lacked a final newline, and the suite's check-style survey had skipped it because an untracked file is invisible to `git ls-files` | ENV-TRAP | 1 round
M1 | check-style attributed the new crate's 17 unsafe tokens to '.' because the crate files were untracked (attribution scans git ls-files); git add fixed it and the rerun attributed correctly | ENV-TRAP | 1 round
M2 | write overwrote docs/todo/x86-64-ports-share-one-rom-path.md, which the plan commit a29c7693 already carried; caught in the staged-diff review, restored with git checkout HEAD -- | UNGUARDED | 1 round
M2 | quiet-host.sh's load check died on gawk again (M0 recurrence; todo file quiet-host-load-check-is-a-noop-on-gawk.md exists), suites proceeded unthrottled and passed | ENV-TRAP | 0 rounds
M3 | first twin gate run failed rom_is_released_once_after_the_boot_plan: M3's own kernel growth (28 KiB measured) exceeded the 24 KiB slack against the M2 pin 127781; re-pinned to the measured 127753 in the same commit per the same-series rule | MISSING-FACT | 1 gate round
M2 | the M2 unsafe bullets carried reasons written from the pre-strip layout: the line numbers were right but seven reasons named the wrong code (e.g. cpu.rs:68 called 'interrupt enable/disable', actually the stack builder); found while drafting the PR body, corrected in a follow-up commit | MISSING-FACT | PR-draft round
review | the [MMU] integration test passed even without the CR3 write (the loader's root is also non-zero and page-aligned), so goal (C) had no pin; the maintainer's review caught it; fixed with the kernel-side read-back assertion the reviewer offered | UNGUARDED | 1 review round
review | the V entry and PR body called the 14185/2837 totals 'integration tests'; they are unit-plus-integration (cargo test --workspace) — the CI job's 185 is the -p tests-integration scope | MISSING-FACT | 1 review round
review | the M2 decision claimed extending by-hand-env.sh 'would trip check-skills' — wrong fact: check-skills only checks that SKILL.md-named paths exist; the twin was left out of the rerun procedure on that false premise | MISSING-FACT | 1 review round
review | install_kernel_tables shipped without the rationale doc comment checklist §4 requires for each new unsafe item; the review asked, the answer was yes | MISSING-FACT | 1 review round
review | the rationale doc claimed the read-back assertion reports a wrong root or table content; those faults reset the machine before the comparison runs and before the IDT exists — the assertion only catches a dropped write | MISSING-FACT | 1 review round
review | the V entry called a4086393 the final head after ee775641 changed the twin kernel; step V requires verify on the final head and the post-fix gates omitted it | MISSING-FACT | 1 review round
review | M2/M3 entries counted only integration-directory binaries (48/49 for totals spanning 134/135) and called five ordinary tests/ files build-script-generated | MISSING-FACT | 1 review round
review | the rationale's Evidence section claimed a boot to [KERNEL] Starting proves the mappings work; it proves only the mappings used before that line — later ranges could fault | MISSING-FACT | 1 review round
review | the AGENTS.md toolchain notes enumerate the custom-target directories but the R1 commits did not add arch/x86/x86_64-mmu's rosx-mmu.json to the list | MISSING-FACT | 1 review round
review | the M0 todo quiet-host-load-check-is-a-noop-on-gawk.md outlived main's #255 fix (which deleted two same-bug todos); the merge kept ours only because the filename differed — the open awk-failure part now lives in quiet-host-reads-an-awk-failure-as-quiet.md | MISSING-FACT | 1 review round
