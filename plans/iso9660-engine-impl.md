# ISO9660 engine — implementation evidence log

Parent document: `plans/iso9660-engine.md`. Base: `main@2f3b246`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0: the plan's `--set_all_file_dates =0` does not exist as written: xorriso 1.5.6 refuses `0` ("Cannot decode timestring '0'") and accepts `@0` without it overriding file mtimes. Reproducibility instead comes from touching every source file to the epoch (`touch -d @0`) plus `SOURCE_DATE_EPOCH=0` for the descriptor dates; two runs give one byte-identical image across different `mktemp` paths.
- M0: xorriso's mkisofs face cannot master multiple versions of one file (`FILE.TXT;1` and `;2`), so the fixture's "versions" are the `;1` suffixes; multi-record handling is pinned by M1's synthetic tests, where the plan already puts the rules a real tool does not produce.
- M0: the awk that writes the block pattern runs under `LC_ALL=C`: a UTF-8 locale encodes bytes above 127 as two bytes and skewed `data.bin` from 10 240 to 12 288 bytes on the first master. The script header records the trap.
- M0: the cut name is `LONGER_N.TEX;1`, mastered from source `longer_name.text`, matching the plan's example exactly.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
