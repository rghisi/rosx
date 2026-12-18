# RAM-disk root: ramfs mounted at boot and populated from the ROM — implementation evidence log

Parent document: `plans/ramfs-boot-root.md`. Base: `main@5b94486`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Approval: the maintainer approved the reserved `ram` device name and the `system::boot_plan` grammar additions on 2026-12-18 (conversation), before any code.
- `design-review`: `docs-for.sh` reported no changed files at start. Invariants kept: `vfsd` owns no block storage (ramfs is heap, not a block device); the ROM never enters the VFS (`init` stays its only reader); dispatch, routing and Busy guards stay engine-blind (new arm only in `MountedEngine`, `MountHandle`, `MountMetadata`); the `Mount` wire format is unchanged.
- The `ram` mount lives in the generic `impl<D: BlockDevice> VfsStore<D>` (`mount_ram`, `checked_mount_name`), so the unit tests run it over the fake store; `mount_device` (the `RemoteWindow` impl) only dispatches to it. The mount-target checks moved into `checked_mount_name`; the order of the checks (invalid dir, then busy device, then busy name, then mount point) is unchanged for block devices.
- M0 as a separate commit was folded into M1: the existing 68 `vfsd` tests are the characterisation and still pass.

## Milestones

### M0 — pin the behaviour

Folded into M1 (see Decisions taken).

### M1 — `vfsd` mounts a ramfs

Edits: `apps/vfsd/src/fs.rs` (`Ram` arms, `RAM_DEVICE`, `mount_ram`, `checked_mount_name`, `device_busy` and `format_device` exemptions, seven tests), `apps/vfsd/src/main.rs` (log line), `apps/vfsd/Cargo.toml`, `xtask/arch-rules.txt` (vfsd may depend on ramfs), `docs/architecture/vfs.md`, `fs-engines.md`.

- `cargo test -p vfsd -- --test-threads=1`: 75 passed, 0 failed. Proves the ram volume mounts at `/` with no other volume, holds a 256 KiB file, mounts twice independently, refuses a taken name, a missing directory and a file as mount point, is never a busy device, refuses `format`, and its mount point is `NotPermitted` to `rmdir`.
- `cargo xtask check`: `==> check: all stages green`. Proves the style, arch and ISA gates and every unit suite hold with the new dependency edge.
- Not run: the QEMU suites (M4).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
