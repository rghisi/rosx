# ISO9660 engine — `vfsd` mounts a CD image and loads programs from it

> **Status:** planned (2026-12-26). Written against `main@2f3b246`. Nothing in this plan is built yet.
> **Origin:** the maintainer wants the PlayStation port (PR #252) to boot from CD-ROM and load binaries from it. The filesystem engine is the first piece, and it needs no PlayStation hardware.
> **Evidence base:** `apps/vfsd/src/{fs,blk,error_map}.rs`, `apps/blockd/src/namespace.rs`, `fs/core/src/{engine,device,error}.rs`, `fs/fat/src`, `fs/partition/{fixtures/generate.sh,tests/standard_tools.rs}`, `fs/partition/src/{mbr,rule}.rs`, `protocol/block/src/manager/client.rs`, `tests-integration/src/{qemu,fat_disk}.rs`, `arch/x86/x86-runner/src/lib.rs`, `xtask/{arch-rules.txt,src/main.rs}`, `.github/workflows/ci.yml`; an image mastered with `xorriso` 1.5.6 (`-as mkisofs -iso-level 1`) and read back by hand; two runs with fixed dates and `-no-pad` gave identical 76 KiB images.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/vfs.md`, `docs/architecture/fs-engines.md` and `docs/architecture/disk-and-blockd.md` first.

## Goal

A. A new read-only engine, `fs/iso9660` (crate `rxiso`), implements the `fs/core` `Engine` treaty.

B. `mount <device> <dir>` detects an ISO9660 volume and mounts it.

C. On x86_64 and x86_32, an image attached as the second IDE disk mounts, lists, reads and runs a program.

What does not change: `system`, `protocol/*`, the VFS and block wires, `blockd`, `atad`, the 486 floor. No new `unsafe`. No new dependency for build, test or CI: `xorriso` runs once, by hand, to generate committed test images (`docs/decisions/iso-test-images-are-mastered-by-xorriso.md`).

## Today

- `vfsd` knows three engines: `MountedEngine::{Rxfs,Fat,Ram}`. `probe_volume` (`apps/vfsd/src/fs.rs`) looks for the rxfs magic, then a FAT boot sector, else answers `NotFormatted`.
- `RemoteWindow::new` accepts any engine unit that is a whole multiple of the device block, so a 2048-byte unit works on a 512-byte disk. The manager client splits reads into 128-block requests.
- `blockd` reads sector 0 and exposes a drive whole when it finds no MBR signature. The mastered image has 32 KiB of zeros at the start.
- The mastered image has `CD001` at byte 32769 and a logical block size of 2048. Names read as `INIT.CFG;1`, `SHELL.;1` (no extension) and `LONGER_N.TEX;1` (cut to 8.3); directories have no suffix.
- `FsError` has no read-only variant. `error_map::fs` sends `Unsupported` to `VfsError::Unsupported`.
- `cargo xtask check` runs `cargo test --workspace`, so a new crate's tests are in the gate.
- The `echo` ELF is about 50 KiB on x86_32 and 54 KiB on x86_64 (release).
- **Unverified:** QEMU's IDE disk serves the image unchanged and `blockd` names it `ata0d1` (M0).

## Design

**Crate.** `fs/iso9660`, package `rxiso`, `no_std`, depends on `fs-core` only, as the other engines do (`docs/architecture/fs-engines.md`). Three modules: `descriptor` (primary volume descriptor), `record` (directory record and name), `volume` (`FileSystem<D>` and the `Engine` impl). The first two are pure parsers over byte slices.

**Unit.** The engine's `BlockDevice` unit is 2048 bytes. It never calls `write_block`, `write_blocks` or `flush`.

**Accepted volumes.** Descriptor at block 16 with type 1, `CD001`, version 1 and logical block size 2048. Another block size is `Unsupported`. Only the primary descriptor is read: no Joliet, no Rock Ridge (`docs/decisions/iso9660-reads-only-plain-names.md`).

**Records.** A record does not cross a block. A zero length byte moves to the next block. Flag `0x02` is a directory; a record with flag `0x04` (associated file) is skipped. The data starts after the extended attribute blocks. Multi-extent (flag `0x80`) and interleaved files are listed, and `open` answers `Unsupported`. System-use bytes after the name (PlayStation XA data lives there) are ignored.

**Names.** Drop `;<version>`, then a trailing `.`; show lower case; compare without case, as `rxfat` does.

**Read-only.** `create`, `mkdir`, `rmdir`, `remove` and `write` answer `Unsupported`. `sync` answers `Ok`.

**Hostile input.** The parsers are total: no panic, no index past a buffer. An extent past the device, or a record longer than the rest of its block, is `Corrupt`. A walk is bounded by the directory's declared size, and that size by the device.

**Handles.** An open table with generation-checked handles, so a closed handle is `BadHandle`, as in the other engines.

**Fixtures.** As `fs/partition/fixtures`: `fs/iso9660/fixtures/generate.sh` masters tiny images with `xorriso`, and the images are committed. The script builds its own source tree, so the tests can name every expected name, size and byte. It sets `SOURCE_DATE_EPOCH=0`, `--set_all_file_dates =0` and `-no-pad`; its header records the `xorriso` version. No test runs the tool. Each image starts with 32 KiB of zeros, so `check-style` takes it as binary and asks for no final newline.

**The program in the image.** A committed image cannot hold a built ELF: it differs per arch and goes stale. The image holds `bin/echo` as a 128 KiB placeholder that starts with a unique marker. The integration test copies the image, finds the marker and writes the fresh ELF over it. The loader ignores the zeros after the ELF (**Unverified:** M3).

**Cost.** `lookup` is O(path depth × directory blocks); nothing is cached. `read` sends each run of whole blocks as one `read_blocks` call and uses a one-block buffer for the unaligned ends.

**`vfsd`.** `VolumeKind::Iso` and `MountedEngine::Iso`. The probe runs only after rxfs and FAT both refuse, so today's volumes are detected as before. It reads block 16 only when the device holds at least 17 such blocks and 2048 is a multiple of its block size. `format` is unchanged.

## Milestones

### M0 — pin the behaviour
`fs/iso9660/fixtures/generate.sh` and the committed images: one for the engine (files, a file of several blocks, versions, a cut name, nested directories, a directory of more than one block) and one for the integration case (`hello.txt`, the `bin/echo` placeholder). Add `tests-integration/tests/iso_flow.rs`: start a copy of the image with `QemuSession::spawn_with_hdd_disk`, and pin that `attach` lists `ata0d1` whole and that `mount ata0d1 /cd` fails as not formatted. The case runs only where the port has a boot disk.
Gate: `cargo xtask check`; `cargo xtask test` on x86_64 and on x86_32 (`ROSX_ARCH=x86_32`), `iso_flow` green; a second run of `generate.sh` with the recorded version leaves `git status` clean.

### M1 — the engine
`fs/iso9660`, the workspace `members` and `default-members` entries, `rxiso: fs-core` in `xtask/arch-rules.txt`. Unit tests build images in `#[cfg(test)]` and cover each rule under Design that a real tool does not produce: each refused field, a record at a block end, multi-extent, interleave, a stale handle, every write operation.
Gate: `cargo test -p rxiso`; `cargo xtask check`.

### M2 — the real images
`fs/iso9660/tests/standard_tools.rs`, after `fs/partition/tests/standard_tools.rs`: mount the engine image with `include_bytes!` and compare every name, size and byte with what `generate.sh` wrote; read across block ends and past the end of a file.
Gate: `cargo test -p rxiso --test standard_tools`; `cargo xtask check`.

### M3 — `vfsd` mounts it
The `VolumeKind` and `MountedEngine` arms, the `vfsd` dependency and its `arch-rules.txt` row. Change the M0 case: the test writes the built ELF over the placeholder; the mount succeeds; `ls /cd` and `cat /cd/hello.txt` show the content; `/cd/bin/echo` runs from the shell; `mkdir /cd/x` and `rm /cd/hello.txt` fail and the file stays. Record the size of the `vfsd` ELF before and after, on both arches.
Gate: `cargo xtask check`; `cargo xtask test` on both x86 arches, `iso_flow` green.

### M4 — docs
`docs/architecture/fs-engines.md` and `docs/architecture/vfs.md`: the engine, its invariant (read-only, never writes the device) and the detection order.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- The CD driver `psxcdromd`, the `cd` source in `blockd`, the PlayStation disc builder, booting from disc: later plans, after PR #252's M3.
- Joliet, Rock Ridge, XA Form 2, multi-extent files, a directory cache: `docs/todo/iso9660-extensions.md`.
- Changing the disc while it is mounted (the VFS wire has no unmount): the same todo.
