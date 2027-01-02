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

## Review questions

1. The architecture docs still match the code: M0 only characterized `DeviceTable::read`, and M1 preserves the IPC release rule while implementing the plan's read loop. No documentation claim was invalidated.
2. `DeviceTable` names the lower-layer `Provider` trait. M1's `Destination` is a private enum and the syscall is behind a closure; no concrete lower-layer type enters a public signature.
3. Both public M1 read functions retain the `UserDataHandle` guard on every return and error path. The pure loop creates no resource and adds no release route.
4. The M1 vector loop allocates at most one 4096-byte tail per data read, plus a one-byte probe when a chunk ends; it has no 4096-byte stack bounce buffer. The fixed-slice path allocates nothing. M2 and V will measure the production path.
5. Nothing is added to `system` or `protocol/*`; the maintainer approval question is not triggered.
6. The M0 table is the current baseline. M1 has no performance claim yet; V will compare its final measurements against M0 rather than the old `d03602b` figures.
7. M1 uses the same 4096-byte bound on x86_32, adds no unsafe code or atomics, and has no production caller until M2. The x86_32 integration and final baseline runs remain required.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
