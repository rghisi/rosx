# CLI help convention — implementation evidence log

Parent document: `plans/cli-help.md`. Base: `main@63ca205`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0: the gate (M6 `check_help.rs`) targets the 45 names in `system::boot_disk::APP_DIRECTORIES`, not every directory under `apps/`. `apps/dummy` exists but is not in the table and has no `src/main.rs` (it is `lib.rs` + `app.rs`), so a directory-wide gate would fail on it. Every name in the table has `src/main.rs`; some also have `src/lib.rs` (`tcp`, `ted`, `shell`, `tcpd` and the daemons) — the gate checks `main.rs` as the plan says.

## Milestones

### M0 — pin the behaviour

Settled the four **Unverified:** claims:

1. Apps that read arguments: **22**, not "about 20". `grep -l "usrlib::args" apps/*/src/*.rs | wc -l` → 22: arp, ata, attach, bench, cp, exiter, format, fsbench, init, ip, mkdir, mount, ne2k, pci, ping, pi, rmdir, rm, stress, tcp, ted, threads.
2. `usrlib` hosts host unit tests today: `cargo test -p usrlib` → 52 unit + 3 handle-kind-guard tests passed, 0 failed. A pure formatting module with no syscalls fits the crate as it is.
3. Source files per app: `ls apps/*/src` — all 45 apps in `APP_DIRECTORIES` have `src/main.rs`. `tcp`, `ted`, `shell`, `tcpd`, `vfsd`, `atad`, `blockd`, `inputd`, `ipd`, `ne2kd`, `pcid`, `ps2d` also have `src/lib.rs`. `apps/dummy` is not in the table (see Decisions taken).
4. Size limits: there is no ROM byte-cap constant. The ROM ships as `INITRD.BIN` on the 64 MiB unified boot disk (`xtask/src/boot_disk.rs`, `BOOT_DISK_BYTES = 64 * 1024 * 1024`); current content is far below it. `docs/app-elf-size-investigation.md` is an old investigation whose proposals were not adopted (release profile is still plain `release`, no `strip`, no LTO); it sets no live limit. The growth that matters is additive help strings; V records the delta.

Per-app ELF sizes (bytes, `cargo xtask build x86_64` and `cargo xtask build x86_32`, release profile, head `a4e029c`):

| app | x86_64 | x86_32 |
|---|---:|---:|
| arp | 46800 | 43556 |
| ata | 47304 | 43988 |
| atad | 47064 | 45088 |
| attach | 39888 | 36256 |
| bench | 34296 | 32404 |
| blockd | 65432 | 58888 |
| bulk | 25256 | 23712 |
| conway | 24528 | 23248 |
| cp | 52104 | 48588 |
| echo | 24856 | 22680 |
| exiter | 23296 | 21396 |
| format | 43656 | 40388 |
| fsbench | 66400 | 62232 |
| init | 71024 | 66096 |
| inputd | 25304 | 24244 |
| ip | 53128 | 49260 |
| ipd | 61952 | 59708 |
| leaky | 21536 | 19708 |
| mem | 23312 | 22248 |
| mkdir | 43616 | 40332 |
| mount | 43688 | 40404 |
| ne2k | 45352 | 41736 |
| ne2kd | 54384 | 50932 |
| pci | 32704 | 30088 |
| pcid | 37840 | 35264 |
| pi | 37944 | 36408 |
| ping | 38704 | 35372 |
| pong | 32816 | 30556 |
| ps | 26960 | 25228 |
| ps2d | 25608 | 23688 |
| randomd | 22088 | 20280 |
| rm | 43592 | 40308 |
| rmdir | 43616 | 40332 |
| shell | 69336 | 65804 |
| snake | 28312 | 27152 |
| spinner | 21528 | 19788 |
| stress | 48744 | 45248 |
| tcp | 41568 | 38608 |
| tcpd | 75752 | 71788 |
| ted | 77408 | 71984 |
| tetris | 29040 | 27356 |
| threads | 29128 | 26596 |
| vfs | 57416 | 54436 |
| vfsd | 229504 | 231484 |
| waitset | 31576 | 29780 |
| **sum** | **2077648** | **1956928** |

ROM images: `target/rosx-user/rom.img` = **616985** bytes (x86_64); `target/rosx-i486-user/rom.img` = **592089** bytes (x86_32).

Existing usage-text survey (input to M1–M4): `arp`, `ata`, `attach`, `cp`, `exiter`, `format`, `ip`, `mkdir`, `mount`, `ne2k`, `pci`, `rmdir`, `rm`, `tcp` print ad-hoc usage lines; `ip`, `ata`, `ne2k`, `arp`, `pci` print `unknown subcommand: x`; `stress` prints `Unknown test: … (available: …)`; `bench` has the same shape via its `Err(unknown)` arm.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=a4e029c91f67 seconds=38`. The gate is green on the unchanged tree.
- `cargo test -p usrlib` → 52 + 3 passed, 0 failed. usrlib hosts host tests; a pure help module fits.
- Exiter integration case on both arches (target `boot_and_exit_status`, by-hand with `ROSX_KERNEL_ELF` from `by-hand-env.sh`, `--test-threads=1`): x86_64 `1 passed` in 7.27s; x86_32 `1 passed` in 7.18s. `usage: exiter [code|panic]` + exit 2 holds on both.

This proves: the plan's factual base is correct with one count corrected (22 apps, not ~20), no size limit is near, and the exiter usage line the plan must keep byte-identical is pinned by a passing case on both arches.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
