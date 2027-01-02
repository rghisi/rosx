# IPC copy reduction — stop copying a payload that is already in place

> **Status:** planned (2026-12-30). Written against `main@d03602b`, updated on 2027-01-02 against `main@668c14a`. Nothing in this plan is built yet.
> **Origin:** a review of the `vfsd` → `blockd` → `atad` and `tcpd` → `ipd` → `ne2kd` stacks. The maintainer chose to remove incidental copies first, with no service merged.
> **Evidence base:** `usrlib/src/ipc/data.rs`, `protocol/block/src/client.rs`, `protocol/block/src/manager/client.rs`, `protocol/vfs/src/client.rs`, `apps/blockd/src/{main,provider,namespace}.rs`, `apps/atad/src/main.rs`, `apps/vfsd/src/{blk,fs}.rs`, `kernel/src/syscall/ipc.rs`, `kernel/src/ipc/{data_manager,ipc_manager}.rs`, `docs/architecture/ipc-and-futures.md`, `docs/architecture/disk-and-blockd.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the two architecture docs above first.

## Goal

- **A.** `read_data` reads into its destination. It uses no stack bounce buffer.
- **B.** The block data path (`blockd`, `atad` writes, `vfsd`'s `RemoteWindow` and volume probe) fills one buffer of known size instead of copying between several.
- **C.** `VfsFile::read` reads straight into the caller's buffer, and `Vfs::read_whole` reads straight into the image it returns.

The wire format, `system/`, the syscall ABI, the kernel and the 486 floor do not change. No new `unsafe`. The maintainer approved the client code changes under `protocol/block` and `protocol/vfs` on 2026-12-30.

This plan promises no speed-up. See **Baseline**.

## Today

`read_data` (`usrlib/src/ipc/data.rs`) loops: zero a 4096-byte stack array, `IpcDataRead` into it, `extend_from_slice` into a `Vec`, until a read returns 0. Every payload ends with one extra empty round.

The kernel returns `min(dst.len(), remaining)` bytes (`IpcDataManager::copy_out`), so a short read means the object is drained.

`Block::read_blocks` and `Manager::read_blocks` take the `Vec` from `read_data` and `extend_from_slice` it into a second `Vec`. `RemoteWindow::read_block` and `read_blocks` then `copy_from_slice` that into the engine's buffer. `VfsFile::read` copies the `read_data` result into the caller's buffer. `Vfs::read_whole` reads into a 4096-byte staging array and then appends that to the image it returns.

`blockd` has two providers, `ata` (`atad`) and `cd` (`cdd`, psx), both behind `BlockProvider`. `cdd` is read-only and only attaches the objects it replies with, so it needs no change. The psx root volume is read through `blockd` and `RemoteWindow`, so this plan changes its read path.

Copies of a disk read payload between `atad`'s buffer and the engine's buffer, counting one data write syscall or one data read syscall as one copy:

| Step | Today | After |
|---|---|---|
| `atad` attach | 1 | 1 |
| `blockd`: read syscall, `Vec` extend, client extend | 3 | 1 |
| `blockd` attach | 1 | 1 |
| `vfsd`: read syscall, `Vec` extend, client extend, `copy_from_slice` | 4 | 1 |
| **Total** | **9** | **4** |

A write goes from 6 copies to 4: attach, read, attach, read.

The kernel makes two copies inside each of those syscalls, through a temporary buffer (`Request::ReadData` and `Request::WriteData` in `kernel/src/syscall/ipc.rs`). This plan does not change that: `docs/todo/ipc-data-syscalls-bounce-buffer.md`. The temporary buffer for a read is allocated and zeroed at the length the caller passes, with IF=0, so user space keeps each read at 4096 bytes or less.

### Baseline

These figures predate `main@668c14a`, which changed how `atad` waits and flushes. Do not compare a new run with them: M0 measures again.

`fsbench /fsbrun 2`, best of 3 windows, three boots per port, QEMU 8.2.2 under TCG (no KVM), 4 cores, at `d03602b`:

| Row | x86_64 runs | x86_32 runs |
|---|---|---|
| `fsbench_read_full` (1 MiB, 4 KiB chunks), ms | 420, 520, 460 | 390, 420, 390 |
| `fsbench_read_small` (512 B), ns/op | 447916, 458333, 364583 | 442708, 495098, 421875 |
| `fsbench_elf_load` (`/games/snake`), ms/op | 34.0, 38.3, 37.0 | 40.7, 37.7, 29.3 |
| `fsbench_control` (CPU only), ns/op | 77500, 60000, 75000 | 203125, 207500, 207500 |

Runs of one tree differ by 10–40 %, so this bench cannot show a gain of a few percent.

How to run it: write this file as `tests-integration/tests/zz_tmp_baseline.rs`, run it, then delete it. It is never committed.

```rust
use std::time::Duration;
use tests_integration::qemu::QemuSession;

#[test]
fn baseline() {
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", Duration::from_secs(180));
    let mark = session.mark();
    session.send_line("fsbench /fsbrun 2");
    session.expect_output_since(mark, "bench.done suite=fsbench", Duration::from_secs(500));
    println!("{}", session.content_since(mark));
}
```

```bash
cargo xtask build x86_64
ROSX_KERNEL_ELF=$PWD/target/rosx/release/rosx cargo test -p tests-integration --test zz_tmp_baseline -- --nocapture
cargo xtask build x86_32
ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=$PWD/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test zz_tmp_baseline -- --nocapture
```

The build needs `mtools` and `qemu-system-x86`.

## Design

### `usrlib`

The copy loop becomes a pure function over a reader, so it has host tests. Two public functions use it:

```rust
pub fn read_data(token: u32) -> Result<Vec<u8>, IpcError>;
pub fn read_data_into(token: u32, destination: &mut [u8]) -> Result<usize, IpcError>;
```

- Each syscall asks for at most `READ_CHUNK_BYTES` (4096).
- A short read ends the loop. After a full chunk that could be the end, one read into a 1-byte array asks whether more follows.
- `read_data` grows the `Vec` and reads into its new tail. It must not grow it just to learn that the object is drained.
- `read_data_into` returns the count. A payload longer than `destination` is `IpcError::Data(DataError::TooLarge)`.
- Both take the `UserDataHandle` first, as `read_data` does today, so the object is released on every path, errors included.

### Block path

- `Block::read_blocks` and `Manager::read_blocks` become `read_blocks_into(.., blocks, destination: &mut [u8])`. `destination.len()` must be a non-zero multiple of `blocks`. Each request fills its own slice. A reply shorter or longer than its slice is `ClientError::Protocol`. Today a short, non-empty reply is accepted; this is a deliberate tightening. Delete `read_blocks`: it has no caller left.
- `Provider::read` takes `destination: &mut [u8]`. `DeviceTable::read` allocates `count * block_size` from the entry and still returns a `Vec`. `read_master_boot_record` allocates the same way.
- `blockd` and `atad` know a write payload's size: `count * block_size`, or `count * SECTOR_BYTES`. Both use `read_data_into` and answer `BlockError::Protocol` on a count that differs. The `ATA` face in `atad` follows the same rule with `AtaError::Protocol`. For an unknown device name, `blockd` still answers `NotFound` and the object is still released.
- `RemoteWindow::read_block` and `read_blocks` pass the engine's buffer to the client. `probe_volume` and `probe_iso` in `apps/vfsd/src/fs.rs` allocate their head buffers and use the same call.

### VFS client

`Vfs::read_whole` sizes the image from `stat` and reads into its unfilled part, without the staging array. It still asks for at most `DATA_READ_CHUNK_BYTES` (4096) at a time: a larger request is `docs/todo/vfs-read-whole-4k-staging.md` and needs its own measurement. A size that does not fit `usize` is `ClientError::Protocol`. A read of 0 before the end stays `ClientError::Truncated`, and the file is closed on every error path, as today.

`VfsFile::read` calls `read_data_into` on `buf[total..total + min(count, buf.len() - total)]` and answers `ClientError::Protocol` when the result differs from `count`. A `count` larger than the space left then fails as a data error and releases the object, where today it panics in `copy_from_slice`.

### Invariants

- Release follows the read rule (`docs/architecture/ipc-and-futures.md`): unchanged.
- `vfsd` dials `blockd` only (`docs/architecture/disk-and-blockd.md`): unchanged.
- The protocol clients use `KernelTransport` directly and have no host tests for the data path. The `usrlib` loop tests and the integration suites pin it.

## Milestones

### M0 — pin the behaviour

No production change.

- Add a `blockd` namespace test, unless one already pins it: a slice read returns exactly the bytes the provider answered for `base + block`, `count * block_size` long.
- Run the suites below on the unchanged code and record the verdicts in the evidence log. `ipc_vfs` writes and reads back 131072 bytes, which spans several requests.
- Run **Baseline** again on the host that executes the plan and record it. A baseline from another host is not comparable.

Gate: `cargo xtask check` passes. `ipc_vfs`, `ipc_bulk`, `vfs_hdd_flow`, `partitioned_hdd_flow`, `fat_partition_flow`, `iso_flow`, `blockd_refresh_witness`, `tcp_slirp` and `ip_slirp` pass on x86_64 and x86_32. `cd_rom_flow`, which checksums every program read from the disc, passes on psx after `cargo xtask build psx`. Load `qemu-integration-debugging` first. If this host cannot run psx, say so in the evidence log and leave that row to CI.

### M1 — `usrlib` reads in place

Files: `usrlib/src/ipc/data.rs`, `usrlib/src/ipc/mod.rs` (export `read_data_into`).

Host tests of the loop with a scripted reader: empty object; shorter than one chunk (one read); an exact multiple of the chunk (ends on the 1-byte probe); longer than one chunk; destination exactly filled; destination too small; a read error at the first and at a later read; no request above 4096 bytes. `read_data_into` has no production caller until M2, so land M1 and M2 as two commits pushed together.

Gate: `cargo test -p usrlib` and `cargo xtask check` pass.

### M2 — one buffer on the block path

Files: `protocol/block/src/client.rs`, `protocol/block/src/manager/client.rs`, `apps/blockd/src/{main,provider,namespace}.rs`, `apps/atad/src/main.rs`, `apps/vfsd/src/{blk,fs}.rs`.

Update the `FakeProvider` in `namespace.rs`. Add a `blockd` test that `DeviceTable::read` hands the provider a buffer of `count * block_size` for a block size other than 512.

Gate: `cargo test -p blockd -p vfsd -p atad -p block-protocol` and `cargo xtask check` pass. The M0 integration list passes on x86_64, x86_32 and psx (`cd_rom_flow`).

### M3 — the VFS client reads in place

File: `protocol/vfs/src/client.rs`.

Gate: `cargo test -p vfs-protocol` and `cargo xtask check` pass. `ipc_vfs`, `pipes`, `elf_launch_failure` and `ted_edit` pass on x86_64 and x86_32. `cd_rom_flow` passes on psx.

### V — merge evidence

`cargo xtask verify all` through the `xtask-verify` skill, on the final head. Plain `verify` covers only x86_64 and x86_64-mmu, and `usrlib` changes every port. The container run in `AGENTS.md` is an option when the host lacks a port's tools. Then **Baseline** again, three boots per port. Record every value, the SHA of each tree and the percent difference. If the best of the three new runs is worse than the worst M0 run for a row, write `WARNING: threshold exceeded:` with the row, the port, the percent and `(limit: worst M0 run)` in the evidence log and in the PR description. `fsbench_control` shows how much of a difference is the host.

## Out of scope

- Passing a data object through `blockd` without reading it (needs a syscall for reads): `docs/todo/ipc-data-pass-through.md`.
- Taking `blockd` out of the data path: `docs/todo/blockd-out-of-the-data-path.md`.
- Forwarding payloads past `ipd`: `docs/todo/ipd-forwards-payloads.md`.
- The kernel's temporary buffers: `docs/todo/ipc-data-syscalls-bounce-buffer.md`.
- The second copy in the `ata` client (`protocol/ata`, used by the `ata` CLI only): `docs/todo/ata-client-second-copy.md`.
- A larger request size in `Vfs::read_whole`: `docs/todo/vfs-read-whole-4k-staging.md`.
- `read_data` callers that do not know the size (network daemons and clients, `vfsd` writes) get **A** and nothing more.
