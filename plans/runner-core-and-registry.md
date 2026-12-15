# Runner core and registry — select and launch a platform without naming `x86-runner`

> **Status:** planned (2026-12-13). Written against `main@d4d6b8c`. Nothing in this plan is built yet. **Execute after `plans/arch-family-dirs.md` (PR #221) has merged**: this plan writes crate paths in the post-move layout (`arch/x86/x86-runner`, `arch/x86/x86_64`, ...). Before that PR lands, read `arch/x86-runner` for `arch/x86/x86-runner`. This plan supersedes `plans/platform-runner-abstraction.md`.
> **Origin:** the maintainer wants `xtask` and `tests-integration` decoupled from the `x86-runner` crate before the RISC-V port, so a new family adds a crate instead of editing every call site. The earlier plan for this work (written 2026-11-21) is stale: the types it builds on no longer exist.
> **Evidence base:** `arch/x86-runner/src/{lib,chain,main}.rs`; `xtask/src/{arch,boot_disk,boot_image,main}.rs`; `tests-integration/src/{arch,qemu,fat_disk}.rs`; `xtask/arch-rules.txt`; `plans/platform-runner-abstraction.md`; `plans/x86-runner-unification.md`; `docs/architecture/boot-media-and-harness.md`; `grep -rn x86_runner` over `xtask` and `tests-integration`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/boot-media-and-harness.md` first.

## Goal

A. One table of per-platform build facts (`PlatformFacts`) replaces the two copies in `xtask/src/arch.rs` and `tests-integration/src/arch.rs`, and the boot-disk path rule that exists three times.
B. A host-side `PlatformRunner` trait with an abstract `SessionSpec` describes how QEMU is launched; `x86-runner` implements it; a small registry selects a runner by name. `xtask` and `tests-integration` select and launch through the core and the registry, and the harness stops writing IDE and ne2k flag strings.
C. The decoupling is proven by dependency arrows: after M3, `xtask` and `tests-integration` name `x86-runner` only where the x86 boot-disk builder needs it (see Design, "Residual coupling").

Unchanged: x86 behaviour, QEMU command lines, image bytes, artifact paths, the `ROSX_*` environment variables, `cargo xtask` commands, the `run.sh` argv contract, the kernel, `system/`, `protocol/*`, the apps. No ABI or wire change. No new `unsafe`. No 486-floor change. No new third-party dependency.

## Today

Verified on `main@d4d6b8c` (pre-move paths; the post-move paths add `x86/`):

1. **Three overlapping arch definitions.** `x86_runner::Arch` (`arch/x86-runner/src/lib.rs:8`: `name`, `from_name`, `qemu_binary`); `tests_integration::Arch` (`tests-integration/src/arch.rs`: `kernel_manifest`, `kernel_target_spec`, `kernel_dir_name`, `kernel_binary`, `user_dir_name`, `boot()`); `xtask::ArchSpec` (`xtask/src/arch.rs:9`: the same facts plus `kernel_package`, `user_target_spec`, `boot`, `rom_apps`). Four facts appear in both tables.
2. **The runner surface** is small: `Arch`, `LaunchMode`, `ImageError`, `run_medium`, `qemu_command`, `attach_ne2k_isa`, `attach_ne2k_pci`, `attach_persistent_hdd`, plus private `boot_disk_image`, `hdd_drive_arg`, `persistent_hdd_image`, `ensure_hdd_image`, plus `pub mod chain` and a binary (`src/main.rs`). There is one boot medium: the unified boot disk, for both arches.
3. **Call sites of `x86_runner::`:** `xtask/src/{arch 3, boot_disk 1, boot_image 7, main 6}`, `tests-integration/src/{arch 5, fat_disk 3, qemu 6}` (from `grep -c`).
4. **Device topology leaks into the harness.** `tests-integration/src/qemu.rs` writes `if=ide,index=1,media=disk,format=raw,file=...` (lines 92, 108) alongside the same string in `x86-runner` (`hdd_drive_arg`). `QemuSession` has 8 `spawn*` constructors (`qemu.rs:40-122`).
5. **The boot-disk path rule** `<kernel_dir_name>-boot-disk.img` exists in `x86-runner` (`boot_disk_image`), `xtask/src/boot_disk.rs:24`, and as test fixtures.
6. **Residual coupling that is not the runner:** `xtask/src/boot_image.rs` and `boot_disk.rs` and `tests-integration/src/fat_disk.rs` assemble the x86 chain-boot disk with `x86_runner::chain` and `Stage2Flavor::for_arch(x86_runner::Arch)`. A RISC-V port has no stage1/stage2.
7. **Arrows** (`xtask/arch-rules.txt:59,68,69`): `tests-integration: input-protocol libc rxpart system tempfile x86-runner`; `x86-runner: anyhow bootloader rxpart tempfile`; `xtask: rxpart system x86-runner`. `check-arch` enforces them; every new crate needs a line.
8. **`ROSX_ARCH` semantics** (`tests-integration/src/arch.rs`): unset or empty selects x86_64, `x86_32` selects x86_32, anything else panics with `ROSX_ARCH is set to '<v>'; valid values are: x86_64, x86_32`. Unit tests pin the text.
9. `cargo xtask check` runs `cargo test --workspace` excluding `tests-integration`, so unit tests in `runner-core`, `runner-registry` and `x86-runner` are in the gate; harness unit tests are not (`xtask/src/main.rs`, test stage).
10. **Unverified:** that the QEMU argument vectors the harness builds today equal what the trait path will build. Settled at M0 (pinned) and M2/M3 (compared).
11. **Unverified:** that this environment has `qemu-system-i386`, `qemu-system-x86_64` and `mtools`. Settled at M0 with `command -v`. Every gate row that needs them is **Unverified:** until the executor runs it.
12. **Unverified:** the exact line numbers above after PR #221. The executor re-greps at M0.

## Design

Principles followed: "the shared treaty holds the contract, not the mechanism" and "translation lives at the boundaries" (`AGENTS.md`). Placement follows "platform code goes in `arch/<platform>/`; x86-family code that is not bit-width-specific goes in `arch/x86/`".

### Crates

| Crate | Path | Depends on |
|---|---|---|
| `runner-core` (new, host lib) | `arch/runner-core` | none |
| `x86-runner` (kept, adapted) | `arch/x86/x86-runner` | `runner-core`, `anyhow`, `rxpart` |
| `runner-registry` (new, host lib) | `arch/runner-registry` | `runner-core`, `x86-runner` |

`xtask` and `tests-integration` depend on `runner-core` and `runner-registry`. `arch/runner-core` and `arch/runner-registry` sit directly under `arch/` because they belong to no family. Each new crate needs a line in `xtask/arch-rules.txt` and a workspace member in the commit that adds it.

### `PlatformFacts` (the one table)
`name`, `kernel_package`, `kernel_manifest`, `kernel_target_spec`, `user_target_spec`, `kernel_dir_name`, `kernel_binary`, `user_dir_name`, and a derived `boot_disk_path(target_dir)` implementing the `<kernel_dir_name>-boot-disk.img` rule once. Pure data, no filesystem access. `xtask::ArchSpec` keeps what is its own (`rom_apps`) and holds a facts reference instead of the duplicated fields.

### The trait
```
trait PlatformRunner: Sync
    fn facts(&self) -> &PlatformFacts
    fn qemu_command(&self, spec: &SessionSpec) -> Result<Command, UnsupportedRequest>

struct SessionSpec {
    mode: LaunchMode,                // Interactive | Headless, as today
    boot_disk: PathBuf,              // the unified boot disk
    data_disks: Vec<PathBuf>,        // 0 or 1 today
    nic: Option<Nic>,                // Ne2kIsa { multicast } | Ne2kPci
}
```
- x86 maps `boot_disk` to the `rosxboot` device and the first data disk to IDE index 1 (the topology `atad` and the boot plan assume). More than one data disk is `UnsupportedRequest`, naming the request.
- `qemu_command` returns a builder; the caller may still extend it with session-control knobs (monitor socket, piped stdio). The runner never knows them.
- `run_medium` (derive the unified disk path and refuse a missing one by naming `cargo xtask build` for that arch) becomes a facts-driven helper plus the same refusal text; the exact text is pinned at M0.
- **Not added, because nothing would call it** (`AGENTS.md`: no production API without a caller): `BootMedium`/`DirectKernel`/`CdImage`, `build_image`, `Capability`/`supports`, test capability guards. The RISC-V port adds them with their first caller. Recorded in `docs/todo/runner-direct-kernel-and-capabilities.md`.

### Registry
`runner_registry::find(name) -> Option<&'static dyn PlatformRunner>` and `all()`. `xtask::arch::find`/`ALL` and the harness's `ROSX_ARCH` parsing both delegate to it. The harness keeps its behaviour exactly: unset or empty selects x86_64; an unknown value panics with `ROSX_ARCH is set to '<v>'; valid values are: <registry names>`, which for today's registry is the same text. The harness `Arch` enum and `boot()` back-reference are deleted. **`x86_32` keeps its own explicit comparisons** in `check-isa` and `era-image` (`spec.boot != x86_runner::Arch::X86_32`): these commands are x86_32-specific, so they compare the registry name `"x86_32"`.

### Residual coupling (stated, not hidden)
The x86 boot-disk builder (`xtask/src/boot_image.rs`, `boot_disk.rs`, `tests-integration/src/fat_disk.rs`, `x86_runner::chain`, `Stage2Flavor`) stays x86-specific. After this plan `xtask` and `tests-integration` still depend on `x86-runner` for it. The arrow check in V asserts exactly those call sites and no others (see M3 Gate). Generalising the builder needs the RISC-V port's boot decision, so it is `docs/todo/boot-disk-builder-is-x86-specific.md`.

### Paper check: does the trait fit RISC-V?
Written before building, so the trait is not accidentally x86-shaped. No crate exists for it.

| Member | x86_64 / x86_32 (today) | riscv64 (sketch, `qemu-system-riscv64`) |
|---|---|---|
| `facts` | names, target JSONs, dirs | `rosx-riscv64` names; same fields |
| `qemu_command` base | `-cpu 486` (x32), `-debugcon stdio -no-reboot`, `-display none` headless | `-machine virt -cpu rv64 -bios default -no-reboot -display none`, plus `-kernel` |
| `boot_disk` | IDE `rosxboot` device, `bootindex=1` | does not fit: a direct-kernel platform has no boot disk, so the RISC-V plan makes the field an `Option` or adds a medium variant (`docs/todo/runner-direct-kernel-and-capabilities.md`) |
| `data_disks`, `nic` | IDE index 1, ne2k | `UnsupportedRequest` until a driver exists |

The one honest finding: `boot_disk: PathBuf` is slightly x86-shaped. It stays a plain `PathBuf` now because it has callers and nothing else does; changing a field's type when a second platform appears is a one-line, compiler-guided edit.

### Decisions that can wait
- Where the boot-disk builder lives: default "stays in `xtask` and the harness" (todo above).
- Whether `runner-registry` stays a crate or folds into `runner-core` when a feature-gate exists: default "crate" (the core cannot depend on implementations).

## Milestones

### M0 — pin the behaviour
No production code changes; tests only, in `arch/x86/x86-runner`, `xtask` and `tests-integration`, passing on the unchanged code.

1. `command -v qemu-system-i386 qemu-system-x86_64 mdel`; record the result (settles claim 11).
2. `x86-runner` unit tests asserting the **complete** argument vector (not fragments) of `qemu_command` for every arch x mode in use (x86_64 and x86_32, Interactive and Headless), and of `attach_ne2k_isa`, `attach_ne2k_pci`, `hdd_drive_arg` and `attach_persistent_hdd`. The existing tests (`lib.rs:235-335`) assert fragments.
3. Pin the `run_medium` refusal text and the `ROSX_ARCH` panic text (exists) and the facts strings: a test per arch in `xtask` and in `tests-integration` asserting `kernel_target_spec`, `kernel_dir_name`, `kernel_binary`, `user_dir_name`, `kernel_manifest` and the boot-disk path. These are today's duplicated tables; M1 replaces them with one.
4. Record in the evidence log, with the commands: `grep -c 'x86_runner::'` per file (claim 12), the sha256 of `target/rosx-boot-disk.img` and `target/rosx-i486-boot-disk.img` after `cargo xtask build` and `cargo xtask build x86_32`, and the case counts from `cargo xtask test` per arch.

Gate: `cargo xtask check` green; the new tests pass on the unchanged code; the evidence log holds the baseline.

### M1 — one table of build facts
- Add `arch/runner-core` with `PlatformFacts` and `boot_disk_path`; workspace member; `runner-core:` line in `xtask/arch-rules.txt`; `x86-runner` and `xtask` and `tests-integration` arrows updated.
- `x86-runner` exposes the facts for its two ports. `xtask::ArchSpec` and the harness take the overlapping fields from them; `boot_disk_path` replaces the three copies.
- The M0 facts tests must pass **unchanged**: they are the proof the strings did not move.

Gate: `cargo xtask check`; `cargo xtask build` and `cargo xtask build x86_32` produce the same artifact paths and the boot-disk hashes equal M0's; `cargo xtask test` and `ROSX_ARCH=x86_32` suite per arch (**Unverified:** until QEMU is available).

### M2 — the trait, the registry, and `xtask` on them
- `runner-core` gains `PlatformRunner`, `SessionSpec`, `Nic`, `LaunchMode`, `UnsupportedRequest`, `ImageError`. `x86-runner` implements it as one `X86Runner` with two statics. Add `arch/runner-registry` (`find`, `all`) with its arrow line.
- `xtask` (`prepare_medium`, `launch`, `arch::find`/`ALL`, the `check-isa` and `era-image` comparisons) and the `x86-runner` binary use the trait and the registry. The old free functions stay; the harness still calls them.
- Unit tests: the trait path reproduces M0's pinned vectors **byte for byte**; the boot disk at the boot device, the first data disk at IDE index 1, both NIC models, a second data disk rejected by name, the interactive default adds the persistent disk and the PCI NIC exactly as `launch` does today.

Gate: `cargo xtask check`; `cargo xtask build`; `cargo run --manifest-path arch/x86/x86-runner/Cargo.toml -- <kernel> x86_64 --no-run` succeeds; manual `cargo xtask run [arch]` reaches the shell prompt (**Unverified:** needs QEMU).

### M3 — the harness builds sessions from a `SessionSpec`
- The 8 `QemuSession::spawn*` constructors keep their names and signatures and build a `SessionSpec`, going through one private path (derive the disk, `qemu_command`, session-control knobs, spawn). The duplicated attach sequences and the `if=ide,index=1` strings disappear from `tests-integration`.
- `tests_integration::Arch` is replaced by registry selection with the same `ROSX_ARCH` semantics; its unit tests carry over. The x86 free functions and `x86_runner::Arch` are deleted once their last caller is gone.
- Update `xtask/arch-rules.txt`: `tests-integration` and `xtask` keep `x86-runner` only if the residual-coupling call sites still need it.

Gate: `cargo xtask check`; `git grep -n 'x86_runner' -- xtask tests-integration` prints only lines in `xtask/src/boot_image.rs`, `xtask/src/boot_disk.rs`, `tests-integration/src/fat_disk.rs` (the residual builder); `git grep -n 'if=ide' -- tests-integration` prints nothing; full `cargo xtask test` (x86_64) and `ROSX_ARCH=x86_32 cargo test -p tests-integration -- --test-threads=1` with the absolute `ROSX_KERNEL_ELF` (**Unverified:** needs QEMU).

### M4 — docs and bookkeeping
- `docs/architecture/boot-media-and-harness.md`: a "Platform runners" paragraph (core, facts, registry, where an implementation lives, the residual coupling) and one invariant line. Update `AGENTS.md` only if a fact it states changed. Check with `git grep -n 'x86_runner::\|tests_integration::arch' -- docs AGENTS.md`.
- Mark `plans/platform-runner-abstraction.md` "Superseded by `plans/runner-core-and-registry.md`" in its Status line; no other edit to it.
- Delete `docs/todo/arch-registry-for-new-families.md` if PR #221 has landed it (this plan completes it).

Gate: `cargo xtask check` green; the grep above prints nothing stale.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head. Compare against M0: boot-disk hashes identical, per-arch integration case counts equal, `git grep` arrow check from M3 still clean. Any difference is a finding to explain before merge.

## Out of scope

- The RISC-V runner crate, `DirectKernel`/CD media, `build_image` and capability guards: `docs/todo/runner-direct-kernel-and-capabilities.md`.
- Generalising the x86 boot-disk builder (`boot_image.rs`, `boot_disk.rs`, `fat_disk.rs`, `x86_runner::chain`): `docs/todo/boot-disk-builder-is-x86-specific.md`.
- Feature-gating `x86-runner` out of builds that do not need it (meaningful only with a second implementation).
- `xtask`'s `boot_test` machine table, which tests the x86 bootloader stages.
- The console-channel and key-injector seams: `plans/harness-console-channels.md` (shares `tests-integration/src/qemu.rs`; whichever lands second rebases).
