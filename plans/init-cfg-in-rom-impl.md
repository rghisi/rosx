# Init config in the ROM — implementation evidence log

Parent document: `plans/init-cfg-in-rom.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **M3 grammar-test fallback (settled at M0):** `apps/init` has no host unit-test path — `cargo test -p init` exits 0 and runs zero tests (`#![no_std]` bin with `test = false`, no lib target; `cargo test -p usrlib` by contrast builds and runs host test binaries). Per the plan's fallback, M3 moves the surviving grammar tests (`parse_step`, `parse_program`, `conf_lines`) into `tests-integration` boot cases — the grammar is only observable through real boots — and records the loss of fine-grained unit coverage in the plan. The builder tests (`encode`, step/byte caps) die with the builder they pin. The grammar stays in `init` alone; no `system` or new-crate fallback.

## Milestones

### M0 — pin the behaviour

No code edits — M0 is pure characterisation on the unchanged tree (`6663b9c`); this log entry is the only edit. Every **Unverified:** claim of the plan, settled with the exact command and result:

1. **Protocol constant strings.** `rg -n "SERVICE_NAME|SOURCE_NAME_UART|SOURCE_NAME_PS2KEYBOARD" protocol`: `ata_protocol::wire::SERVICE_NAME` = `"ATA"` (`protocol/ata/src/wire.rs:1`); `block_protocol::manager::wire::SERVICE_NAME` = `"BLOCKD"` (`protocol/block/src/manager/wire.rs:5`); `vfs_protocol::wire::SERVICE_NAME` = `"VFS"` (`protocol/vfs/src/wire.rs:4`); `input_protocol::wire::SERVICE_NAME` = `"INPUTD"`, `SOURCE_NAME_PS2KEYBOARD` = `"PS2KEYBOARD"`, `SOURCE_NAME_UART` = `"UART"` (`protocol/input/src/wire.rs:3-5`); `pci_protocol::wire::SERVICE_NAME` = `"PCI"` (`protocol/pci/src/wire.rs:5`). The NE2K probe literal `"NE2K"` equals `net_protocol::wire::SERVICE_NAME` (`protocol/net/src/wire.rs:1`).
2. **ROM consumers.** `rg -n "rom::encode" xtask tests-integration`: three call sites — `xtask/src/main.rs:143` (`pack_rom`), `xtask/src/main.rs:608` (xtask's own recipe test), `tests-integration/src/fat_disk.rs:72` (`install_initrd_with`, which parses the *built* ROM and re-encodes it with extra entries). No consumer carries its own file list: every ROM consumer goes through `collect_rom_files`/`pack_rom` or re-encodes the built image. Claim holds.
3. **Banner text.** `rg -rn "boot plan of"` over the tree: no match in `tests-integration` or `xtask`; the only producer is the banner itself (`apps/init/src/main.rs:68`) plus past plan logs. The banner may change with no test touching it.
4. **`.cfg` vs the style gate.** `rg -n "\.cfg" xtask/src`: no match. `check_style.rs` surveys tracked `*.rs` files for the comment/hazard rules, while `final_newline_rule` walks every tracked file (`git ls-files`). `init.cfg` files are exempt from the comment rule but must end with a newline.
5. **`apps/init` host test path.** `cargo test -p init`: exit 0, zero tests (no `Running`/`test result` line at all). See the Decisions-taken entry: the M3 fallback applies.
6. **`init.cfg` ROM round trip.** `system::rom::encode` asserts a name ≤ `ROM_MAX_NAME_BYTES` (57); `init.cfg` is 8 bytes. `RomImage::parse` accepts any non-empty UTF-8 name ≤ 57 bytes; the round trip is pinned by `roundtrip_preserves_names_offsets_lengths_and_blobs` and `maximum_name_at_bound_parses` (`system/src/rom.rs`); `usrlib::rom::find` matches the exact name with no separate bound. Claim holds.
7. **Free-KiB slack arithmetic.** `tests-integration/tests/rom_release.rs` asserts `free + FREE_SLACK_KIB (24) >= pinned` (127848 / 128134 / 255650 KiB). One extra ROM entry adds `(1 + 8 + 8)` record bytes plus content (a few hundred bytes; ≤ 1 KiB total). The ROM is released page-rounded (`release_bytes ∈ [size, size + 4096)`), so the worst-case effect on post-release free is one extra 4 KiB page held — under the 24 KiB slack. The pins hold arithmetically; they are not edited unless the case fails.
8. **riscv64-virt wording.** `rg -n "BootPlan|boot_plan" docs`: no match in `docs/architecture/riscv64-virt.md` (matches are `AGENTS.md:47` and `docs/architecture/boot-plan.md`). But `riscv64-virt.md:19` describes "the seven-step boot plan of `docs/architecture/boot-plan.md`" — M4 rewrites that sentence around `init.cfg`.
9. **x86_32 plan block.** The `BootPlan` block of `arch/x86/x86_32/src/main.rs` is identical to x86_64's; only the path spellings differ (`system::boot_plan::BootPlan`, `kernel::future::FutureOwner::Kernel`).

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=6663b9c33db8 seconds=27` (`target/suite-logs/m0-check.log`); rerun on the edited tree as `m0-check-final`: `PASS exit=0 seconds=25` (DIRTY-TREE: this log's own edit, committed as `d0c4134` — the M0 commit). The three release kernels and the boot disks were built first with `cargo xtask build x86_64`, `x86_32`, `riscv64` (all green).

**Baseline case runs** (prebuilt release kernels, `--test-threads=1`; logs under `/home/ghisi/tmp/opencode/`):

- x86_64: `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<repo>/target/rosx/release/rosx cargo test -p tests-integration --test disk_boot --test rom_release -- --test-threads=1` → `disk_boot` 8 passed, `rom_release` 1 passed, exit 0.
- x86_32: same with `target/rosx-i486/release/rosx-x86_32` → 8 passed + 1 passed, exit 0.
- riscv64: same with `target/rosx-riscv64/release/riscv64` → the 8 `disk_boot` cases pass through the `requires_boot_disk` guard (riscv has no boot-disk flow; 0.00 s) and `rom_release` passes for real, exit 0.

**Baseline `[INIT]` sequences.** Manual headless captures on the built boot disks / direct kernel boot, runner-exact commands, the harness `spawn()` topology (no data disks, no NIC), TCG (`/dev/kvm` is not usable for this user). The captures live on the host (`/home/ghisi/tmp/opencode/boot-<arch>.log`); M2 re-captures the same way and compares:

- **x86_64** — `[ROM] addr=0xffff80000014e000 size=682089 files=9`; `[INIT] boot plan of 12 steps`; `starting rom:atad` / `ATA ready`; `starting rom:blockd` / `BLOCKD ready`; `running rom:attach`; `starting rom:vfsd` / `VFS ready`; `starting rom:inputd` / `INPUTD ready`; `starting rom:ps2d` / `PS2KEYBOARD ready`; `running rom:mount`; `/init.cfg not available`; `starting /srv/pcid` / `PCI ready`; `starting /srv/ne2kd` / `NE2K service exited before ready`; `handing over to /bin/shell`; `[ROM] released addr=0xffff80000014e000 bytes=684032`; `rose>`.
- **x86_32** — the identical 12-step sequence (`size=647497 files=9`, released `bytes=651264`).
- **riscv64** — `[ROM] addr=0x88200000 size=2344671 files=33`; `[INIT] boot plan of 7 steps`; `starting rom:vfsd` / `VFS ready`; `starting rom:inputd` / `INPUTD ready`; `starting rom:uartd` / `UART ready`; `running rom:mount` (then `mount ok device=ram dir=/` from the tool); the `conf rom:unpack.recipe` step logs nothing on success; `handing over to /bin/shell`; `[ROM] released addr=0x88200000 bytes=2344671`; `rose>`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | resume.sh could not read PR 239: gh is unauthenticated in this environment; the branch had to be resolved by hand via git fetch pull/239/head plus git ls-remote | ENV-TRAP | a few minutes per resume; blocks the PR body/title update until a token exists
M0 | a background build chain was assumed killed by its explicit timeout at 10 minutes; it was not — a second identical chain was launched and both ran to completion | ENV-TRAP | one duplicated cold build chain of wall time; harmless because cargo serialises on the target lock
