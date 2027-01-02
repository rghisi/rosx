# IPC copy reduction — implementation evidence log

Parent document: `plans/ipc-copy-reduction.md`. Base: `main@d03602b`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 is test-only. `DeviceTable::read` keeps its existing `Provider` trait boundary, base translation and bounds checks; the new `FakeProvider` payload control exists only under `#[cfg(test)]`. No ABI, wire, kernel, `system`, `protocol/*`, dependency or `unsafe` change is needed.
- The temporary baseline test repeats the plan's single-boot body three times per port to satisfy the required three boots per port. It is untracked and was removed after the runs. M0 establishes the new baseline; the plan forbids comparing these values with the superseded `d03602b` figures.
- `docs-for.sh` maps this test change to `docs/architecture/disk-and-blockd.md` and checklist sections 1 and 2. No stop-and-ask trigger applies.
- M0 is commit `428348fcc1280911fa0839229db35ffa18ecc226`.
- M1 keeps the loop private and pure over a reader closure. `Destination::Vec` reads into newly allocated tail space; `Destination::Slice` reads into the caller's slice. A probe byte is appended to the next 4096-byte chunk rather than discarded, and a full fixed destination returns `IpcError::Data(DataError::TooLarge)` when another byte remains. `read_data_into` is exported now but has no production caller until M2, as the plan specifies.
- The later `docs-for.sh` pass also names `exit-status-and-ownership.md` and `syscall-edge.md` through the handle and syscall imports. M1 changes neither kernel ownership nor the syscall edge; it preserves the existing `UserDataHandle` release guard and adds no wire layout or `system`/`protocol/*` contract.
- M1 is commit `9679824ac25b168a5eceb7ecc1e314b403e74111`.
- M2's protocol-path stop-and-ask trigger was checked against the real diff: only client method signatures and buffer ownership change; no request/reply layout, `system` contract, syscall ABI or wire value changes. The plan records maintainer approval for the `protocol/block` and `protocol/vfs` client changes on 2026-12-30.
- M2 uses checked `count * block_size` allocation in `DeviceTable`, and `read_blocks_into` rejects zero blocks, an empty destination or a destination not divisible by the block count. An overlong data object maps `DataError::TooLarge` to `ClientError::Protocol`; a short object is rejected by the exact copied-byte check.
- `blockd` probes the device before allocating a write buffer. If probing fails or the size is invalid, it calls `read_data_into` with an empty destination solely to release the token, then returns the original `NotFound`/protocol error. Normal writes read exactly `count * block_size` bytes; `atad` uses `count * SECTOR_BYTES` on both ATA faces.
- M2 leaves `vfsd` storage ownership and the `Engine`/`BlockDevice` treaties unchanged: `RemoteWindow` and both volume probes pass their allocated buffers to the client instead of copying a returned vector.
- M2 is commit `0dd274d09ca6b8194c8dcaeaaa036610d0d7770e`.
- M3 is commit `57bbcaf789bfb113eb3372494d6a6409d952f0c0`.
- M3's protocol-path trigger was checked against the actual diff: `Vfs::read_whole` and `VfsFile::read` change only user-space buffer handling; no VFS request/reply layout or `system` contract changes. The plan's 2026-12-30 approval covers the `protocol/vfs` client work.
- M3 converts the `stat` size to `usize` before opening the file, preallocates the image and tracks `filled` separately. The review fix makes `VfsFile::read` distinguish a length/count mismatch (`Protocol`) from a count that exceeds the remaining buffer (`Data(TooLarge)` when the object length equals `count`); a `TooLarge` from a bounded read is mapped to `Protocol`, and every path releases the token.
- The final `docs-for.sh` pass also names `fs-engines.md`; M3 does not change the `Engine` or `BlockDevice` traits, engine constructors, or any engine implementation, so those invariants remain untouched.

## Review questions

1. The architecture docs still match the code: M0 characterized the namespace, M1 preserved the IPC release rule, M2 kept `vfsd` storage ownership and the `Engine`/`BlockDevice` treaties unchanged, and M3 changes no VFS wire contract. The review's stale `read_whole` todo was updated in the same review-fix commit; no architecture invariant was invalidated.
2. `DeviceTable` still names the lower-layer `Provider` trait; M1's `Destination` is private and the protocol clients use the existing transport and error types. No concrete lower-layer implementation enters a public signature.
3. Both public M1 read functions retain the `UserDataHandle` guard on every return and error path. M2's unknown-device write path explicitly releases the token through an empty-destination read before answering `NotFound`; M3 uses the same guarded read path and maps a bounded-read `TooLarge` to `Protocol` only when the object length differs from the reply's `count`.
4. The M1 vector loop allocates at most one 4096-byte tail per data read, plus a one-byte probe when a chunk ends; the fixed-slice path allocates nothing and probes only when full. M2 allocates only known block/write sizes, and M3 preallocates exactly the `stat` image size without a staging array. A 64 KiB scripted object uses 32 requests on the vector path (the retained probe cost) and 17 on a slice with free space; V measured the production loop before this review fix, so the new head needs fresh verification.
5. M3 changes no `system` or wire layout. The protocol client changes are covered by the maintainer approval recorded in the plan; the path trigger was checked against the actual diff.
6. The M0 table remains the baseline. M3 has integration evidence but no new performance claim; V will compare final measurements against M0 rather than the old `d03602b` figures.
7. M3 uses the same 4096-byte IPC read bound on x86_32 and adds no unsafe code or atomics. The x86_32 VFS integration list passed in M3; the final baseline run remains required for V.

## Milestones

### M0 — pin the behaviour

Edits: added `slice_read_returns_the_provider_payload_at_the_slice_base` in `apps/blockd/src/namespace.rs`. The test uses a three-block slice read at slice base + block 5 and checks both the exact 1536-byte provider payload and the forwarded `(drive, block, count)` tuple. `FakeProvider` gained an optional test-only fill byte for this characterization.

The exact commands and verdicts were:

```bash
cargo test -p blockd -- --test-threads=1
# 31 passed; 0 failed. Proves the new namespace characterization and the existing blockd unit tests.

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check
# PASS m0-check exit=0 head=88b0ef16b8ad seconds=242 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check
# PASS m0-check-final exit=0 head=88b0ef16b8ad seconds=58 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-build-x86_64 cargo xtask build x86_64
# PASS m0-build-x86_64 exit=0 head=88b0ef16b8ad seconds=52 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-build-x86_32 cargo xtask build x86_32
# PASS m0-build-x86_32 exit=0 head=88b0ef16b8ad seconds=3 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-build-psx cargo xtask build psx
# PASS m0-build-psx exit=0 head=88b0ef16b8ad seconds=3 DIRTY-TREE
```

The integration commands used the absolute kernel paths printed by `by-hand-env.sh` (and `target/rosx-psx/release/psx` for PSX):

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-integration-x86_64 env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx/release/rosx cargo test -p tests-integration --test ipc_vfs --test ipc_bulk --test vfs_hdd_flow --test partitioned_hdd_flow --test fat_partition_flow --test iso_flow --test blockd_refresh_witness --test tcp_slirp --test ip_slirp -- --test-threads=1
# PASS m0-integration-x86_64 exit=0 head=88b0ef16b8ad seconds=67 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-integration-x86_32 env ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test ipc_vfs --test ipc_bulk --test vfs_hdd_flow --test partitioned_hdd_flow --test fat_partition_flow --test iso_flow --test blockd_refresh_witness --test tcp_slirp --test ip_slirp -- --test-threads=1
# PASS m0-integration-x86_32 exit=0 head=88b0ef16b8ad seconds=61 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-integration-psx env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow -- --test-threads=1
# PASS m0-integration-psx exit=0 head=88b0ef16b8ad seconds=104 DIRTY-TREE
```

These runs prove the unchanged data path on x86_64, x86_32 and PSX, including the 131072-byte `ipc_vfs` roundtrip and the PSX disc checksum flow. The `DIRTY-TREE` note is expected because M0's test and this log are not committed yet; these are milestone gate results, not V merge evidence.

Baseline: three TCG boots per port at head `88b0ef16b8ad67532a871a77da5f7e404bbbbed5`, using the temporary `zz_tmp_baseline.rs` test and `fsbench /fsbrun 2`. Each cell is the `.best` line from that boot (best of its three measured windows). Raw logs are `target/suite-logs/m0-baseline-x86_64.log` and `target/suite-logs/m0-baseline-x86_32.log`.

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-baseline-x86_64 env ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx/release/rosx cargo test -p tests-integration --test zz_tmp_baseline -- --test-threads=1 --nocapture
# PASS m0-baseline-x86_64 exit=0 head=88b0ef16b8ad seconds=56 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-baseline-x86_32 env ROSX_ARCH=x86_32 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test zz_tmp_baseline -- --test-threads=1 --nocapture
# PASS m0-baseline-x86_32 exit=0 head=88b0ef16b8ad seconds=70 DIRTY-TREE
```

| Port | Boot | `fsbench_read_full` (ms) | `fsbench_read_small` (ns/op) | `fsbench_elf_load` (ns/op) | `fsbench_control` (ns/op) |
|---|---:|---:|---:|---:|---:|
| x86_64 | 1 | 470 | 520833 | 42916666 | 110000 |
| x86_64 | 2 | 450 | 515625 | 39583333 | 110000 |
| x86_64 | 3 | 470 | 520833 | 41333333 | 107500 |
| x86_32 | 1 | 630 | 739583 | 50666666 | 345552 |
| x86_32 | 2 | 560 | 713541 | 45333333 | 343750 |
| x86_32 | 3 | 590 | 682291 | 54705882 | 343750 |

Percent difference against a baseline: not applicable at M0; this run is the new baseline. V will record the percent difference against these values. No threshold warning is due yet.

### M1 — `usrlib` reads in place

Edits: `usrlib/src/ipc/data.rs` now has the pure `read_into` loop and private vector/slice destinations; `usrlib/src/ipc/mod.rs` exports `read_data_into`. The scripted-reader tests cover empty and short objects, exact multiples and the one-byte probe, longer objects and probe-byte preservation, exact and insufficient destinations, first and later read errors, and the 4096-byte request bound.

```bash
cargo test -p usrlib -- --test-threads=1
# 149 unit tests passed; 3 handle-kind guard tests and 11 thread guard tests passed; 0 failed.

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check
# PASS m1-check exit=0 head=428348fcc128 seconds=77 DIRTY-TREE
```

These prove the pure loop's scripted behavior and the workspace gate. No QEMU suite is claimed for M1; M2 runs the block-path integration list after its production callers are added.

### M2 — one buffer on the block path

Edits: `Block::read_blocks` and `Manager::read_blocks` are replaced by `read_blocks_into`; `Provider::read` fills a destination; `DeviceTable` and the MBR reader allocate the required block-sized buffer; `blockd` and both `atad` write faces use `read_data_into`; `RemoteWindow` and the VFS volume probes pass their buffers directly. The namespace tests now include a 1024-byte-block, three-block slice read and check the exact payload and forwarded base+block tuple.

The first package-test command failed at compile time because `Manager::list` still needed `read_data`; the import was restored and the identical command then passed all four packages. The new test was also run by its full name: 1 passed, 0 failed.

```bash
cargo test -p blockd -p vfsd -p atad -p block-protocol -- --test-threads=1
# first run: exit=101, missing read_data import; fixed at the cause
# rerun: exit=0, all blockd, vfsd, atad and block-protocol tests passed

cargo test -p blockd namespace::tests::read_allocates_count_times_a_nonstandard_block_size -- --exact --test-threads=1
# 1 passed; 0 failed; 31 filtered out

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check
# PASS m2-check exit=0 head=9679824ac25b seconds=50 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-build-x86_64 cargo xtask build x86_64
# PASS m2-build-x86_64 exit=0 head=9679824ac25b seconds=2 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-build-x86_32 cargo xtask build x86_32
# PASS m2-build-x86_32 exit=0 head=9679824ac25b seconds=1 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-build-psx cargo xtask build psx
# PASS m2-build-psx exit=0 head=9679824ac25b seconds=1 DIRTY-TREE
```

The M0 integration list was rerun on the M2 tree with the same absolute kernel paths:

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-integration-x86_64 env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx/release/rosx cargo test -p tests-integration --test ipc_vfs --test ipc_bulk --test vfs_hdd_flow --test partitioned_hdd_flow --test fat_partition_flow --test iso_flow --test blockd_refresh_witness --test tcp_slirp --test ip_slirp -- --test-threads=1
# PASS m2-integration-x86_64 exit=0 head=9679824ac25b seconds=60 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-integration-x86_32 env ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test ipc_vfs --test ipc_bulk --test vfs_hdd_flow --test partitioned_hdd_flow --test fat_partition_flow --test iso_flow --test blockd_refresh_witness --test tcp_slirp --test ip_slirp -- --test-threads=1
# PASS m2-integration-x86_32 exit=0 head=9679824ac25b seconds=61 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-integration-psx env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow -- --test-threads=1
# PASS m2-integration-psx exit=0 head=9679824ac25b seconds=78 DIRTY-TREE
```

These prove the block path on x86_64, x86_32 and PSX, including writes and reads through `vfsd`, partitioned disks, ISO media and the PSX disc checksum flow. No performance result is claimed from these runs.

### M3 — the VFS client reads in place

Edits: `protocol/vfs/src/client.rs` now preallocates `read_whole`'s image from `stat`, reads into its unfilled slices, and uses `read_data_into` for `VfsFile::read`. The server's `count` is bounded by the remaining destination space before any slice is formed; short results are `Protocol`, and an overlong object returns the guarded data error rather than panicking.

```bash
cargo test -p vfs-protocol -- --test-threads=1
# 78 passed; 0 failed. The protocol clients have no host data-path tests; the integration cases below pin the real path.

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check
# PASS m3-check exit=0 head=0dd274d09ca6 seconds=51 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-build-x86_64 cargo xtask build x86_64
# PASS m3-build-x86_64 exit=0 head=0dd274d09ca6 seconds=1 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-build-x86_32 cargo xtask build x86_32
# PASS m3-build-x86_32 exit=0 head=0dd274d09ca6 seconds=2 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-build-psx cargo xtask build psx
# PASS m3-build-psx exit=0 head=0dd274d09ca6 seconds=1 DIRTY-TREE
```

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-integration-x86_64 env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx/release/rosx cargo test -p tests-integration --test ipc_vfs --test pipes --test elf_launch_failure --test ted_edit -- --test-threads=1
# PASS m3-integration-x86_64 exit=0 head=0dd274d09ca6 seconds=46 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-integration-x86_32 env ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test ipc_vfs --test pipes --test elf_launch_failure --test ted_edit -- --test-threads=1
# PASS m3-integration-x86_32 exit=0 head=0dd274d09ca6 seconds=43 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-integration-psx env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow -- --test-threads=1
# PASS m3-integration-psx exit=0 head=0dd274d09ca6 seconds=77 DIRTY-TREE
```

These prove the VFS read path on x86_64 and x86_32, including the 131072-byte `ipc_vfs` roundtrip, pipes, ELF launch failure handling and editor writes, plus the PSX disc checksum flow. No performance result is claimed from these runs.

## V — merge evidence

`cargo xtask verify all` ran on the clean final head `57bbcaf789bfb113eb3372494d6a6409d952f0c0`:

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify all
# PASS verify exit=0 head=57bbcaf789bf seconds=2420
# ==> verify scope: ran gate, x86_64, x86_64-mmu, x86_32, riscv64, riscv32, psx, boot-test; left to CI: none
```

PASS verify exit=0 head=57bbcaf789bf seconds=2420

There was no `STALE-HEAD` or `DIRTY-TREE` note. The verdict belongs to `57bbcaf7`; the subsequent V evidence-log commits are docs-only.

Final baseline: three TCG boots per port at the same head, using the temporary `zz_tmp_baseline.rs` test and `fsbench /fsbrun 2`. The temporary file was removed afterward. Each cell below is the `.best` line from that boot; `read_full` also records its iteration count and normalized ms/op. Raw logs are `target/suite-logs/v-baseline-x86_64.log` and `target/suite-logs/v-baseline-x86_32.log`.

```bash
bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet v-baseline-x86_64 env ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx/release/rosx cargo test -p tests-integration --test zz_tmp_baseline -- --test-threads=1 --nocapture
# PASS v-baseline-x86_64 exit=0 head=57bbcaf789bf seconds=58 DIRTY-TREE

bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet v-baseline-x86_32 env ROSX_ARCH=x86_32 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-river/target/rosx-i486/release/rosx-x86_32 cargo test -p tests-integration --test zz_tmp_baseline -- --test-threads=1 --nocapture
# PASS v-baseline-x86_32 exit=0 head=57bbcaf789bf seconds=61 DIRTY-TREE
```

| Port | Boot | `read_full` elapsed_ms | iterations | `read_full` ms/op | `read_small` ns/op | `elf_load` ns/op | `control` ns/op |
|---|---:|---:|---:|---:|---:|---:|---:|
| x86_64 | 1 | 390 | 1 | 390 | 447916 | 33500000 | 110000 |
| x86_64 | 2 | 1180 | 3 | 393.333333 | 442708 | 33666666 | 110000 |
| x86_64 | 3 | 390 | 1 | 390 | 447916 | 32750000 | 110000 |
| x86_32 | 1 | 560 | 1 | 560 | 588541 | 43333333 | 343750 |
| x86_32 | 2 | 530 | 1 | 530 | 604166 | 44666666 | 341796 |
| x86_32 | 3 | 550 | 1 | 550 | 562500 | 44166666 | 344444 |

All M0 `read_full` best lines had one iteration, so the M0 table's ms values are directly comparable to the normalized V values. Percentages below are `(V best - comparison) / comparison * 100`; negative means faster. The threshold rule is `V best > M0 worst`, not a comparison with the M0 best.

| Port | Row | M0 best | M0 worst | V best | V vs M0 best | V vs M0 worst | Threshold |
|---|---|---:|---:|---:|---:|---:|---|
| x86_64 | `read_full` (ms/op) | 450 | 470 | 390 | -13.333% | -17.021% | none |
| x86_64 | `read_small` (ns/op) | 515625 | 520833 | 442708 | -14.141% | -15.000% | none |
| x86_64 | `elf_load` (ns/op) | 39583333 | 42916666 | 32750000 | -17.263% | -23.689% | none |
| x86_64 | `control` (ns/op) | 107500 | 110000 | 110000 | +2.326% | +0.000% | none; equal to worst M0 |
| x86_32 | `read_full` (ms/op) | 560 | 630 | 530 | -5.357% | -15.873% | none |
| x86_32 | `read_small` (ns/op) | 682291 | 739583 | 562500 | -17.557% | -23.944% | none |
| x86_32 | `elf_load` (ns/op) | 45333333 | 54705882 | 43333333 | -4.412% | -20.789% | none |
| x86_32 | `control` (ns/op) | 343750 | 345552 | 341796 | -0.568% | -1.087% | none |

No row satisfies the plan's warning condition, so there are no `WARNING: threshold exceeded:` lines. The control row shows the expected host/run variation rather than a claimed speed-up.

## Review fixes — PR #262 review 6589844739

- Inline comment `5122215945` (`usrlib/src/ipc/data.rs`): `Destination::needs_probe` now probes a slice only when it is full; `restart_chunk` starts a fresh 4096-byte chunk when free space remains. `a_slice_with_free_space_does_not_probe_between_chunks` pins 17 requests of 4096 bytes for a 64 KiB object. The vector path retains its original `read_vec_into` loop and one-byte boundary probe, and `a_vec_many_chunks_retains_the_probe_cost` pins the resulting 32 requests; the PR description states that cost. Keeping the vector loop separate also avoids the x86_32 ROM heap-layout regression found by `rom_release`.
- Inline comment `5122215948` (`protocol/vfs/src/client.rs`): the maintainer confirmed `Protocol` for an object longer than `count`. A bounded read maps `TooLarge` to `Protocol`; when `count` exceeds the remaining buffer, the client reads the object once, returns `Protocol` if its length differs from `count`, and returns `Data(TooLarge)` only for an exact object that cannot fit. Both paths retain the handle guard.
- The review-body finding about `docs/todo/vfs-read-whole-4k-staging.md` is addressed by describing the direct destination reads while retaining the 4096-byte per-read cap and its follow-up trigger.
- `docs-for.sh main` was rerun. The `protocol/vfs` path trigger is covered by the maintainer approval recorded in the plan; the diff changes no request/reply layout, `system` contract, syscall ABI, kernel code, dependency or `unsafe` token.
- Current review-question answers: (1) the stale todo is corrected and the architecture invariants remain unchanged; (2) no lower-layer concrete type was added; (3) the existing `UserDataHandle` guard owns every read/release path; (4) the vector path adds one probe request after each non-final full 4096-byte chunk and is pinned by the scripted tests; (5) no new `system` or wire contract was added, and the existing protocol-client approval applies; (6) the earlier `57bbcaf7` measurements are historical for this review-fix head, and no new performance claim is made; (7) x86_32 keeps the same 4096-byte bound and gains no unsafe code or atomics.
- Focused checks on the review-fix working tree: `cargo test -p usrlib -- --test-threads=1` passed 151 unit tests, 3 handle-kind guard tests and 11 thread guard tests; `cargo test -p vfs-protocol -- --test-threads=1` passed 78 tests. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-check cargo xtask check` passed with exit 0 in 70 seconds at `38e7a48371b3` (`DIRTY-TREE`, before the review-fix commit). The clean committed head `23ef75b977b9` then passed `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-check-clean cargo xtask check` with exit 0 in 43 seconds.

### Follow-up: x86_32 ROM layout

The first `verify-review-all` run at `b68bf3d4` failed only `rom_release` on x86_32: free memory was 128062 KiB against the pinned 128109 KiB with 24 KiB slack; the isolated rerun failed with the same values. The previous head `57bbcaf7` passed at 128124 KiB. A data-only run failed identically, while a VFS-only run passed, isolating the shared-loop slice change. The final structure keeps the original vector loop in `read_vec_into` and uses the new probe rule only for slices. On the branch working tree, `cargo test -p usrlib -- --test-threads=1` again passed 151 unit tests plus guard tests, `cargo xtask build x86_32` succeeded, and `review-fix-rom-release` passed with free 128124 KiB and one 816 KiB release. The full verify-all rerun is still required on the new committed head.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M2 | The first block-path package test run failed because Manager::list still needed read_data after the import was narrowed; restored the import and reran successfully | UNGUARDED | one compile/test rerun
M2 | An --exact test filter selected zero tests; reran the new namespace test with its full path | ENV-TRAP | one test rerun
V | plan-status.sh did not recognize the commented PASS verdict; added a standalone PASS line | ENV-TRAP | one docs-only commit
Review | cargo test -p usrlib with two test-name filters was rejected by cargo; reran the ipc::data::tests:: filter | ENV-TRAP | one test rerun
Review | the first git commit attempt left the intended files unstaged; staged them and retried successfully | ENV-TRAP | one commit retry
Verify | verify-review-all at b68bf3d4 failed x86_32 rom_release after the shared slice-loop change | UNGUARDED | one full-suite rerun
Review | the first isolated-loop experiment left Destination::Slice unconstructed | UNGUARDED | one refactor retry
