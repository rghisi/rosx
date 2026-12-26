# ISO9660 engine — implementation evidence log

Parent document: `plans/iso9660-engine.md`. Base: `main@2f3b246`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0: the plan's `--set_all_file_dates =0` does not exist as written: xorriso 1.5.6 refuses `0` ("Cannot decode timestring '0'") and accepts `@0` without it overriding file mtimes. Reproducibility instead comes from touching every source file to the epoch (`touch -d @0`) plus `SOURCE_DATE_EPOCH=0` for the descriptor dates; two runs give one byte-identical image across different `mktemp` paths.
- M0: xorriso's mkisofs face cannot master multiple versions of one file (`FILE.TXT;1` and `;2`), so the fixture's "versions" are the `;1` suffixes; multi-record handling is pinned by M1's synthetic tests, where the plan already puts the rules a real tool does not produce.
- M0: the awk that writes the block pattern runs under `LC_ALL=C`: a UTF-8 locale encodes bytes above 127 as two bytes and skewed `data.bin` from 10 240 to 12 288 bytes on the first master. The script header records the trap.
- M0: the cut name is `LONGER_N.TEX;1`, mastered from source `longer_name.text`, matching the plan's example exactly.
- M1: `rxiso` depends on `fs-core` only, as the other engines do; the `rxiso: fs-core` row in `xtask/arch-rules.txt` keeps check-arch true. No crate outside `fs/` gains a dependency.
- M1: the read-only invariant — the engine never calls `write_block`, `write_blocks` or `flush` — lives in `FileSystem`'s methods: `create`, `mkdir`, `rmdir`, `remove` and `write` answer `Unsupported`, and `sync` answers `Ok` without flushing (unlike rxfat, which flushes). `TestDevice` counts writes and flushes; two tests assert both counters stay zero.
- M1: totality of the parsers lives in `record::record_at` (every field read through `block.get`, so no index can pass the buffer) and in `FileSystem::check_extent` (every directory and resolved record's extent is bounded by the device before a read); a walk is bounded by the directory's declared size, and that size by the device.
- M1: names are `record::display_name` — drop everything from the first `;`, drop one trailing `.`, lower case — matched with `eq_ignore_ascii_case`, mirroring rxfat's `dir::name_matches`. `.`/`\x00` and `..`/`\x01` records never surface.
- M1: interleave detection is the interleave gap byte (offset 27) being non-zero; the committed fixture proves xorriso writes unit 0 and gap 0 for plain files. Multi-extent is flag `0x80`; both are listed, and `open` answers `Unsupported`.
- M1: "the data starts after the extended attribute blocks" is `DirRecord::data_extent`: the record's extent plus the ext-attr field, which is a block count per ISO/IEC 9660:1999 §6.4.4.1 (review round 1 corrected the original `ceil(ext_attr_length / 2048)` byte rounding); xorriso always writes 0 there, so mastered images are unaffected.
- M1: with several visible records of one name, the first in block order wins; associated records (`0x04`) are skipped everywhere. Review round 1 corrected the original claim that a multi-extent chain resolves to its final record: `resolve` now sums the chain's `data_length` over consecutive same-raw-name records and `readdir` lists a chain once. xorriso produces neither shape; `a_multi_extent_chain_lists_once_and_resolves_to_its_total_size` pins it.
- M1: the engine's `BlockDevice` unit is 2048 bytes by contract; `vfsd`'s `RemoteWindow` (M3) is what makes a 512-byte disk present itself in 2048-byte units.
- M2: the real-image test device answers `write_block` and `flush` with a panic — the read-only invariant in its strongest form against the committed image, so any future engine change that touches the device fails the test where it happened.
- M3: detection order — ISO is probed only after the rxfs magic and the FAT boot sector both refuse, so today's volumes detect exactly as before; `probe_volume` reaches `probe_iso` only on a `BootSector::parse` error.
- M3: `probe_iso` reads the 2048 bytes at offset 32 768 (block 16) only when the device holds at least 17×2048 bytes and 2048 is a multiple of the device block size; otherwise `NotFormatted` without touching the device. `rxiso::descriptor::parse` is the single source of the verdict — a PVD that names another block size answers `Unsupported`, not `NotFormatted`.
- M3: the ISO mount's engine unit is 2048 bytes; `RemoteWindow` maps it onto the device's blocks (four 512-byte blocks on the test disk), so the engine never sees the device's sector size.

## Milestones

### M0 — pin the behaviour

Edits:

- `fs/iso9660/fixtures/generate.sh` — masters the fixture image: xorriso 1.5.6, `-as mkisofs -iso-level 1 -no-pad -V ROSXISO`, `SOURCE_DATE_EPOCH=0`, every source touched to the epoch, the block pattern written by `LC_ALL=C awk`.
- `fs/iso9660/fixtures/rosx-test.iso` — the committed image: 219 136 bytes (428×512 = 107×2048), 32 KiB of zeros as the system area, PVD type 1, `CD001`, version 1, logical block size 2048 (both-endian at PVD 0x80). 87 directory entries: `HELLO.TXT;1`, `INIT.CFG;1`, `EMPTY.TXT;1` (0 bytes), `SHELL.;1` (no extension), `LONGER_N.TEX;1` (cut to 8.3), `README.TXT;1` (7 700 bytes, four blocks), `DATA.BIN;1` (10 240 bytes, five blocks, block i is 2048 copies of byte (37·i + 11) mod 256), `NESTED/DEEP.TXT;1` and `MANY/` — a 4-block directory of 60 files.
- `tests-integration/tests/iso_flow.rs` — boots a copy of the image as the second IDE disk, gated on `requires_boot_disk`; pins that `attach ata` lists `ata0d1` whole at the file's own sector count with no slices, and that `mount ata0d1 /cd` answers `NotFormatted`.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → PASS, exit=0, head 654e33a35a9d, 163 s (DIRTY-TREE: the milestone's own edits, uncommitted). Proves the style, arch, build and unit gates accept the fixture, the script and the test file, and that check-style takes the image as binary.
- `bash .claude/skills/xtask-verify/scripts/suite.sh test-64 cargo xtask test` → PASS, exit=0, head 654e33a35a9d, 418 s (DIRTY-TREE); `the_mastered_iso_lists_whole_and_refuses_mount_until_an_engine_reads_it ... ok`. Proves QEMU's IDE disk serves the mastered image unchanged, `blockd` names it `ata0d1` and lists it whole, and today's probe refuses it honestly — the plan's one **Unverified** claim, settled.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh test-32 cargo xtask test` → PASS, exit=0, head 654e33a35a9d, 357 s (DIRTY-TREE); the same iso_flow case `... ok`. Proves the same facts on the 486-baseline port.
- `sh fs/iso9660/fixtures/generate.sh` run twice with the recorded xorriso 1.5.6 → byte-identical images (`cmp`), so a second run leaves the committed image untouched.

### M1 — the engine

Edits:

- `fs/iso9660/Cargo.toml` — package `rxiso`, `no_std` under test-off, dependency on `fs-core` only.
- `fs/iso9660/src/lib.rs` — the three modules and the `FileSystem`/`IsoHandle`/`IsoMetadata` re-export.
- `fs/iso9660/src/descriptor.rs` — the primary volume descriptor parser: type 1, `CD001`, version 1, logical block size 2048 else `Unsupported`, root record at 0x9C via the record parser; 9 unit tests, one per refused field.
- `fs/iso9660/src/record.rs` — the directory record parser (`record_at`, total over byte slices) and `display_name`; 10 unit tests including the block-end crossing, the truncated record and the overrunning identifier.
- `fs/iso9660/src/volume.rs` — `FileSystem<D>`: resolve/readdir/read over `BlockDevice`, generation-checked open table, every write operation `Unsupported`, `sync` `Ok`; 19 unit tests on synthetic images built in `#[cfg(test)]`, covering each rule of the plan's Design that a real tool does not produce: every refused descriptor field, a record at a block end, a zero-length byte ending a block, a record longer than its block, multi-extent chains, interleave, extended attribute blocks, the system-use tail, a stale handle, a read spanning block ends with the middle as one `read_blocks` run, and every write operation with the device's write/flush counters at zero.
- `Cargo.toml` — `fs/iso9660` in `members` and `default-members`.
- `xtask/arch-rules.txt` — the `rxiso: fs-core` row.

Gate:

- `cargo test -p rxiso` → 38 passed, 0 failed. Proves every Design rule of the plan has a test that fails without it.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m1 cargo xtask check` → PASS, exit=0, head 5850377ccb30, 27 s (DIRTY-TREE: the milestone's own edits, uncommitted; warm cache from the preceding `cargo test -p rxiso`). Proves the style, arch, build and unit gates accept the new crate, that `rxiso` is in the workspace test surfaces (`Running unittests src/lib.rs (.../rxiso...)`, all stages green), and that check-arch accepts the `rxiso: fs-core` arrow.

### M2 — the real images

Edits:

- `fs/iso9660/tests/standard_tools.rs` — mounts the committed image with `include_bytes!` over a read-only `BlockDevice` (write and flush panic); 5 tests: the root listing is exactly the nine names `generate.sh` wrote with `many`/`nested` the only directories; every file carries the size `generate.sh` wrote (20/12/0/11/28/7 700/10 240/10 bytes, case-insensitive lookup); `many` carries exactly the sixty fillers at 9/10 bytes; `data.bin` reads back the per-block pattern byte for byte whole, across a block end (offset 1 000, 5 000 bytes) and past the end (0 at 10 240, 5 at 10 235, 0 far past); the five text files read back their exact content, the empty file reads 0, and `readme.txt` opens with `readme line 001 `.

Gate:

- `cargo test -p rxiso --test standard_tools` → 5 passed, 0 failed. Proves the engine reads the image xorriso actually mastered — names, cut name, no-extension name, sizes, pattern and content — not only the synthetic shapes.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m2 cargo xtask check` → PASS, exit=0, head 70818e66acfb, 26 s (DIRTY-TREE: the milestone's own edits, uncommitted; warm cache). Proves the gate accepts the new test target (`Running tests/standard_tools.rs (.../rxiso...)`) and every stage stays green.

### M3 — `vfsd` mounts it

Edits:

- `apps/vfsd/Cargo.toml` — the `rxiso` dependency (first-party, workspace path).
- `apps/vfsd/src/fs.rs` — `VolumeKind::Iso`, `MountedEngine::Iso(IsoFs<RemoteWindow>)`, `MountHandle::Iso`, `MountMetadata::Iso` and every dispatch arm; `probe_iso` after rxfs and FAT refuse; the ISO mount at a 2048-byte unit.
- `xtask/arch-rules.txt` — `rxiso` added to the `vfsd` row.
- `tests-integration/tests/iso_flow.rs` — the M0 case becomes a mounted flow: `mount ata0d1 /cd` answers `mount ok`, `ls /cd` lists all nine root names, `ls /cd/nested` lists `deep.txt`, `cat` reads `hello.txt` and `init.cfg` back, `mkdir /cd/x` and `rm /cd/hello.txt` answer `Vfs(Unsupported)` and the file stays.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m3 cargo xtask check` → PASS, exit=0, head 0bad5c02daf7, 33 s (DIRTY-TREE: the milestone's own edits, uncommitted). Proves the gate accepts the `rxiso` arrow in the `vfsd` row, the rebuilt user ELFs on both arches and the 75 vfsd lib tests.
- `bash .claude/skills/xtask-verify/scripts/suite.sh test-64-m3 cargo xtask test` → PASS, exit=0, head 0bad5c02daf7, 362 s (DIRTY-TREE); `the_mastered_iso_mounts_lists_and_reads_through_the_shell ... ok`. Proves the probe detects the mastered image, the mount serves `ls`/`cat` through the VFS wire and refuses every write.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh test-32-m3 cargo xtask test` → PASS, exit=0, head 0bad5c02daf7, 362 s (DIRTY-TREE); the same case `... ok`, zero failures. The same facts on the 486-baseline port.
- `vfsd` ELF size, before → after: x86_64 252 624 → 265 000 bytes (+12 376); x86_32 251 344 → 267 048 bytes (+15 704). Both readings are the `cargo xtask test` build artifacts of the head each suite ran on.

### M4 — docs

Edits:

- `docs/architecture/fs-engines.md` — the dependency invariant names rxiso; a new invariant states the read-only rule (`create`/`mkdir`/`rmdir`/`remove`/`write` are `Unsupported`, `sync` is `Ok` without a flush, primary descriptor only, 2048-byte blocks only); a design paragraph describes the engine, its name and flag rules, its proof (synthetic tests plus `standard_tools` on the committed image) and its `Iso` arm; the ramfs paragraph now names all four mountable arms.
- `docs/architecture/vfs.md` — the MOUNT invariant names the third detector; the `MountedEngine` enum gains the `Iso` arm; the `RemoteWindow` sentence gains the 2 048-byte window; the auto-detect paragraph carries the probe rule: block 16 read only when the device holds at least 17 such blocks and 2048 is a multiple of its block size, and a PVD naming another block size answers `Unsupported`.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-m4 cargo xtask check` → PASS, exit=0, head f6c8a4c06d57, 26 s (DIRTY-TREE: the milestone's own edits, uncommitted). Proves the doc edits keep every gate green — check-style's index-link rule included, both files already linked from the AGENTS index.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

PASS verify-v2 exit=0 head=a9d45a059623 seconds=882

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-v cargo xtask verify` → FAIL, exit=101, head d2061eb13773, 842 s (clean tree). The gate and the x86_64 and x86_32 build and integration stages were fully green — `the_mastered_iso_mounts_lists_and_reads_through_the_shell ... ok` on both x86 arches — and the run aborted in the riscv64 integration stage on `ctrl_c_cases_share_one_session`: a 30 s timeout waiting for `rose>` after mark 3803, the tail ending at the echoed `ps` line, and the harness register dump showing `pc` and `sepc` at `0x8020049e` (`Riscv64Cpu::halt + 4`) with `scause` the supervisor timer. That is the exact signature of the documented input-stall flake family (`docs/todo/riscv-input-stall-flake.md`, sightings seven and eight), which the commit `a9d45a05` records as a ninth sighting; the boot-test stage never ran because the riscv64 stage aborted the run.
- `bash .claude/skills/xtask-verify/scripts/suite.sh ctrl-c-rv64-rerun env ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<absolute riscv64 kernel> cargo test -p tests-integration --test ctrl_c -- --test-threads=1` → PASS, exit=0, head d2061eb13773, 3 s. Per the `xtask-verify` rule, only a second failure is real; the failing target passed on the same kernel.
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-v2 cargo xtask verify` → PASS, exit=0, head a9d45a059623, 882 s (clean tree, no notes). Zero `test result: FAILED` lines in the whole log; `the_mastered_iso_mounts_lists_and_reads_through_the_shell ... ok` in the x86 integration stages — the case runs only where the port has a boot disk and returns early on riscv, whose runners set `boot_disk: false`, so on riscv64/riscv32 it passes without exercising the ISO flow; the boot-test stage ran to `26 checkpoints, 0 failures, 0 skipped`; the final line is `==> verify: gate, build, integration on every arch, and boot-test all green`. This is the merge evidence: the gate, full integration on every registered arch and the boot test, on the final head.

The first run left the boot-test stage without a verdict and its own verdict FAIL, so it cannot serve as the merge evidence; the full `verify` was rerun once on the clean tree at the final head for exactly that reason — the same shape the eighth sighting's round took (`v4-verify` after `v3-verify`).

## Review round 1

The PR review at head `9fc7f273` (marker `<!-- pr-review:9fc7f273129d08e026d8ebac36a16a1225b246d6 -->`) filed three Required findings and one Note. All four are applied in this round.

Findings and fixes:

1. **Ext-attr units** (`record.rs`, comment 5060818106): the record field at offset 1 is the *number of extended attribute blocks*, not a byte count; `data_extent` rounded bytes up to blocks (`extent + ceil(ext_attr_length / 2048)`). Verified against the primary sources before applying: Linux `isofs` computes `i_first_extent = isonum_733(de->extent) + isonum_711(de->ext_attr_length)`, and ISO/IEC 9660:1999 §6.4.4.1 has the ext-attr record spanning a number of logical blocks equal to the assigned length. Fixed to `extent + ext_attr_length`. The fixture carries ext_attr 0 everywhere, so no image or test-data change. `the_data_extent_adds_the_extended_attribute_block_count` pins the block semantics (ext_attr 0→30, 1→31, 2→32, 255→285), and `extended_attribute_blocks_are_skipped_before_the_data` now places two filler blocks with the data in the third, so the old byte formula would read filler and fail the test.

2. **Multi-extent chains** (`volume.rs`, comment 5060818109): three same-name records listed three times, and `lookup` reported only the first record's size. The reviewer's first option — report the total — is applied: `readdir` dedups consecutive records with the same raw name (a chain lists once), and `resolve` (final component only) sums `data_length` over consecutive same-raw-name records via `chain_total`, with `check_extent` per member and `checked_add` mapping a non-total sum to `Corrupt`. `a_multi_extent_chain_lists_once_and_resolves_to_its_total_size` uses three non-associated `F.BIN;1` records (flags 0x80/0x80/0, extents 18/19/20, sizes 2048/2048/1000): `readdir` lists `f.bin` once, `lookup` reports 5096, `open` answers `Unsupported`; a trailing associated record keeps the skip pin that the old test held (it was the only use of `FLAG_ASSOCIATED`).

3. **Read coalescing** (`volume.rs`, comment 5060818114): the middle-run allocation and copy are gone — a run of whole blocks is read directly into `&mut buf[at..at + run_count * BLOCK_BYTES]`. The first block is read alone only when the offset is unaligned; the last block joins the run when the read ends block-aligned (`tail_used == 0`) and is read alone otherwise; the `run_count == 0` guard covers the two-adjacent-partial-blocks shape. `TestDevice` now records every `read_block` as `(block, 1)` through a non-recording `copy_block` that `read_blocks` also uses, so the shape tests pin the whole device-call sequence: the unaligned read across blocks 18..22 records `[(18, 1), (19, 3), (22, 1)]`, and the new `an_aligned_read_is_one_run_of_whole_blocks` (four whole blocks from offset 0) records `[(18, 4)]`.

4. **Note** (flake todo, comment 5060818116): the ninth-sighting entry ended "the whole `verify` was not rerun for a first failure", contradicting this log — the run *was* rerun (`verify-v2`, PASS at `a9d45a05`) because the aborted run left the boot-test stage without a verdict. The todo entry now says so.

The reviewer is right on the process point: two design rules had no test that fails without them — the chain-resolution semantics (the old test pinned only the associated-record skip, because its associated first record made the chain invisible to `resolve`) and the read run shape (the old test asserted only the middle run, because single-block reads were not recorded) — and the `read` deviation from the plan's Cost rule was not logged at the time. This round adds both pins and this record.

Gate:

- `cargo test -p rxiso` → 39 passed, 0 failed (38 before the round, plus `an_aligned_read_is_one_run_of_whole_blocks`; the chain test rewritten in place).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-r1 cargo xtask check` → PASS, exit=0, head 9fc7f273129d, 31 s (DIRTY-TREE: this round's own edits, uncommitted). Proves the gate accepts the rewritten `read`, the chain summation and the new tests — `rxiso` lib 39 passed and `standard_tools` 5 passed inside the gate's unit stage.
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-r1 cargo xtask verify` → FAIL, exit=101, head 872e14ecc7b6, 202 s. The gate and the x86_64 build were green; the `integration x86_64` stage aborted on `ipc_wake_latency::parked_services_run_before_the_waking_burst_completes` — "pong service ran only after the producer finished", the position-ordering assertion that `plans/integration-flakiness-assessment-2026-11-20.md` rates High (M5 position ordering) and predicts fails only under contention. The run aborted before the x86_32/riscv stages and the boot test, so it carries no verdict for them. The single-target rerun (`verify-r1-rerun-ipc_wake_latency-x86_64`, PASS, exit=0, 3 s, same head) settles it as a flake per the `xtask-verify` rule — only a second failure is real — and the round's changes cannot reach it: `rxiso` is vfsd-side, and the test exercises kernel IPC scheduling. The full verify was rerun once for the same reason the V round's was: an aborted run leaves its stages without a verdict and cannot be merge evidence.
- Side discovery, own commit `cd710856`: `verify-r1`'s output opened with `awk: fatal: cannot use gawk builtin 'load' as variable name` — `quiet-host.sh` named its awk variable `load`, which gawk 5.x reserves, so the fatal silently disabled only the load check (the `pgrep` process checks kept running) and a load-busy host looked quiet. The one-word rename (the shell variable was already `load1`) was exercised by hand in both branches before the commit; the gate's skill-smoke stage passes. `verify-r2` ran with the guard restored. Review round 2 notes `main` carries the same fix via #255, so `cd710856` adds no change there at merge time.
- `bash .claude/skills/xtask-verify/scripts/suite.sh verify-r2 cargo xtask verify` → PASS, exit=0, head cd7108560fca, 860 s (clean tree). Zero `test result: FAILED` lines in the whole log; `parked_services_run_before_the_waking_burst_completes ... ok` in all four integration stages and `the_mastered_iso_mounts_lists_and_reads_through_the_shell ... ok` in the x86 stages — the ISO case returns early on riscv, whose runners have no boot disk; the boot-test stage ran to `26 checkpoints, 0 failures, 0 skipped`; the final line is `==> verify: gate, build, integration on every arch, and boot-test all green`. This is the review round's merge evidence.

PASS verify-r2 exit=0 head=cd7108560fca seconds=860

## Review round 2

The second review at head `3d97ea2c` (marker `<!-- pr-review:3d97ea2c314e9fb93903a96016e1590456031715 -->`) reports no Required findings — all four round-1 findings answered — and two Notes, both applied in this round.

1. **A chain member past the device** (`volume.rs`, comment 5061315899): `chain_total` checks every later member's extent, but no test made one fail. `a_chain_member_past_the_device_is_corrupt` adds the shape: a two-record `F.BIN;1` chain whose second record names block 100 on a 32-block device. `readdir` still lists the name (the directory walk checks only the directory's own extent), and both `lookup` and `open` answer `Corrupt` — pinning the per-member `check_extent` that `a_file_extent_past_the_device_is_corrupt` leaves unpinned for chains.

2. **The quiet-host claim overstates** (this log, comment 5061315904): the gawk fatal disabled only the load check; the `pgrep` process checks kept running. The round 1 section's Side discovery bullet and this log's friction line said the fatal "made every host look quiet"; both now say only the load check stopped, and the PR body agrees.

Gate:

- `cargo test -p rxiso` → 40 passed, 0 failed (39 plus the new chain-member test), `standard_tools` 5 passed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check-r2 cargo xtask check` → PASS, exit=0, head 3d97ea2c314e, 31 s (DIRTY-TREE: this round's own edits, uncommitted). Proves the gate accepts the new test — the gate's unit stage ran `rxiso` lib 40 passed and `standard_tools` 5 passed — and every stage stays green.

No full `verify` rerun this round: the round's commit is a unit test and doc wording only. The `xtask-verify` rule invalidates a `verify` run for commits touching `xtask/` or the kernel, so `verify-r2` (PASS, head `cd7108560fca`, clean tree at run time) stands for the production code. The round's gate evidence at the final head `eeb75d17` is the CI `Unit Tests` run passing there; `check-r2` (PASS, exit=0, head `3d97ea2c314e`, DIRTY-TREE) ran against the round's edits before the commit, and a DIRTY-TREE verdict is not merge evidence.

## Review round 3

The third review at head `eeb75d17` (marker `<!-- pr-review:eeb75d174d8f2246b407ff2799c79a43aba3e575 -->`) reports no Required findings and two Notes — both wording corrections, applied in this round. The review also records that `main` moved to `1a6d3e5` with the `x86_64-mmu` port (#253), that CI's integration jobs test this head's merge onto it, and that the ISO case passes on `x86_64-mmu`, `x86_64` and `x86_32` there; the CI checks at `eeb75d17` were confirmed green (unit tests and all five integration jobs).

1. **The ISO case does not run on riscv** (comment 5061704358): `iso_flow` returns early when `requires_boot_disk` is false, and both riscv runners report `boot_disk: false` (`arch/riscv/riscv-runner/src/lib.rs`, pinned by `the_m6_flow_has_no_boot_disk`), so on riscv64/riscv32 the case passes without exercising the ISO flow. The V section's and round 1's "ok in every integration stage" citations said more than the logs show; they now say the case runs on the x86 ports and skips on riscv, and the PR body's `Not verified` names the riscv ports.

2. **`check-r2` is not the final head's gate evidence** (comment 5061704361): its verdict is DIRTY-TREE at head `3d97ea2c314e` — run before the round-2 commit — and the `xtask-verify` skill refuses a DIRTY-TREE verdict as merge evidence. Round 2's closing paragraph cited it as re-proving the gate at the final head; it now cites the CI `Unit Tests` run passing at `eeb75d17` instead.

Gate: a plans-only round — the commit hook runs the full gate and CI re-runs it at the pushed head; no suite verdict belongs to this round.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the plan's date-pinning command does not work: xorriso 1.5.6 refuses --set_all_file_dates 0 and @0 does not override file mtimes; reproducibility needed touch -d @0 on every source plus SOURCE_DATE_EPOCH=0 | PLAN-DEFECT | one investigation cycle plus a rewritten master recipe
M0 | awk under a UTF-8 locale encoded the pattern bytes above 127 as two bytes and skewed data.bin from 10240 to 12288 bytes; caught only by comparing against the expected pattern | ENV-TRAP | one regeneration cycle
M0 | both new files landed without a final newline; caught by a manual tail check before the gate | ENV-TRAP | minor
M0 | the agent polled a running background suite instead of ending its turn; the user intervened twice to stop the polling loop | ENV-TRAP | user interruptions and wasted turns
M1 | the file-writing tool stripped final newlines from four new files again (second occurrence); a manual tail check before the gate caught them | ENV-TRAP | minor
M1 | Cargo.lock (the rxiso entry) was left out of the M1 commit; the amended commit needed a force-with-lease push; no gate complains about a dirty tree at commit time | UNGUARDED | one amend plus a forced push
M2 | the file-writing tool stripped the final newline from standard_tools.rs (second occurrence in this plan); the tail check before the gate caught it | ENV-TRAP | none, caught before the gate
M3 | the first attempt at the Engine-impl edit guessed the close arm's shape instead of quoting the file; the edit tool refused and the retry quoted the real text | TASK | one refused edit
M3 | the file-writing tool stripped the final newline from the rewritten iso_flow.rs (third occurrence in this plan); the tail check before the gate caught it | ENV-TRAP | none, caught before the gate
V | verify-v aborted in the riscv64 stage on ctrl_c — the ninth sighting of the documented input-stall flake family; the register dump matched the signature recorded in docs/todo/riscv-input-stall-flake.md, the sighting rode in its own commit, and the full verify was rerun once on the clean tree because the aborted run left the boot-test stage without a verdict and a FAIL verdict cannot be merge evidence | ENV-TRAP | one diagnosis cycle plus one full verify rerun (~15 min)
V | the file-writing tool stripped the final newline from the PR body file (fourth occurrence in this plan's sessions); the tail check caught it before update-pr.sh ran | ENV-TRAP | none, caught before the post
review-1 | verify-r1 aborted in the x86_64 integration stage on ipc_wake_latency's position-ordering assertion — the flakiness assessment's High row; the single-target rerun passed in 3 s on the same head, and the full verify was rerun once because the aborted run left the later stages without a verdict | ENV-TRAP | one diagnosis cycle plus one full verify rerun (~15 min)
review-1 | quiet-host's load check never ran on this host: gawk 5.x refuses load as an awk variable name, and the fatal silently disabled only that check — the process checks kept running; verify-r1's output noise exposed it; fixed by a one-word rename in its own commit before the evidence rerun | UNGUARDED | one diagnosis cycle plus a one-word fix
review-1 | the rewritten chain test asserted 5128 where its three records total 5096; the test failure caught it before any gate ran | TASK | one test cycle
review-1 | the first edits of the round guessed resolve's and DirRecord's shape instead of quoting the file; the edit tool refused both and the reads came first | TASK | two refused edits
review-1 | the file-writing tool stripped the final newline from the PR body file (fifth occurrence in this plan's sessions); the tail check caught it before update-pr.sh ran | ENV-TRAP | none, caught before the post
review-2 | docs-for.sh was first called with file paths instead of revs; with stderr suppressed the run looked empty, and reading the script's usage came first | TASK | one wasted run
