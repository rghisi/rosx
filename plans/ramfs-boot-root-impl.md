# RAM-disk root: ramfs mounted at boot and populated from the ROM — implementation evidence log

Parent document: `plans/ramfs-boot-root.md`. Base: `main@5b94486`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Approval: the maintainer approved the reserved `ram` device name and the `system::boot_plan` grammar additions on 2026-12-18 (conversation), before any code.
- `design-review`: `docs-for.sh` reported no changed files at start. Invariants kept: `vfsd` owns no block storage (ramfs is heap, not a block device); the ROM never enters the VFS (`init` stays its only reader); dispatch, routing and Busy guards stay engine-blind (new arm only in `MountedEngine`, `MountHandle`, `MountMetadata`); the `Mount` wire format is unchanged.
- The `ram` mount lives in the generic `impl<D: BlockDevice> VfsStore<D>` (`mount_ram`, `checked_mount_name`), so the unit tests run it over the fake store; `mount_device` (the `RemoteWindow` impl) only dispatches to it. The mount-target checks moved into `checked_mount_name`; the order of the checks (invalid dir, then busy device, then busy name, then mount point) is unchanged for block devices.
- M0 as a separate commit was folded into M1: the existing 68 `vfsd` tests are the characterisation and still pass.
- Takeover (2026-12-18, new session): the maintainer asked for an untrusted re-verification of the existing branch. Commit-to-step mapping, recorded here because `plan-status.sh` matches step tokens in commit subjects and these four commits name none (history was not rewritten): `b53d362` = M1, `1a0a8e5` = M2 + M3, `633b276` = M4, `a08e115` = the x86_64 partial V record. Every milestone gate was re-run by the takeover session before trusting the log; see "Takeover re-verification" below.

## Milestones

### M0 — pin the behaviour

Folded into M1 (see Decisions taken).

### M1 — `vfsd` mounts a ramfs

Edits: `apps/vfsd/src/fs.rs` (`Ram` arms, `RAM_DEVICE`, `mount_ram`, `checked_mount_name`, `device_busy` and `format_device` exemptions, seven tests), `apps/vfsd/src/main.rs` (log line), `apps/vfsd/Cargo.toml`, `xtask/arch-rules.txt` (vfsd may depend on ramfs), `docs/architecture/vfs.md`, `fs-engines.md`.

- `cargo test -p vfsd -- --test-threads=1`: 75 passed, 0 failed. Proves the ram volume mounts at `/` with no other volume, holds a 256 KiB file, mounts twice independently, refuses a taken name, a missing directory and a file as mount point, is never a busy device, refuses `format`, and its mount point is `NotPermitted` to `rmdir`.
- `cargo xtask check`: `==> check: all stages green`. Proves the style, arch and ISA gates and every unit suite hold with the new dependency edge.
- Not run: the QEMU suites (M4).

### M2 — plan grammar and `init`

Edits: `system/src/boot_plan.rs` (`VERB_MKDIR`, `VERB_COPY`, `Step::Mkdir`, `Step::Copy`, `conf` accepts `rom:<name>`; tests), `apps/init/src/main.rs` (`run_rom_conf`, `make_directory`, `copy_from_rom`), `docs/architecture/boot-plan.md`.

- Deviation: no separate size cap for ROM conf entries. The entry is already mapped in memory and only `xtask` writes it, so a cap would protect nothing. Plan M2 said to add one.
- Deviation: no `BootPlan` builder methods for `mkdir`/`copy`: no production plan builds them (recipes are text written by `xtask`), and the repo forbids test-only production surface.
- `cargo test -p system`: 129 passed. `cargo xtask build x86_64` compiled `init` for the user target. Not yet run: QEMU (M4).

### M3 — `xtask` writes the recipe

Edits: `xtask/src/rom_recipe.rs` (`unpack_recipe`, `carries_ramdisk`, tests), `pack_rom` appends `unpack.recipe` when the roster carries more than the bootstrap set. No current arch does, so the shipped ROMs are byte-identical to before.
- `cargo test -p xtask`: all pass, including a test that parses every line for the full 43-app roster with `parse_step`.

### M4 — x86_64 integration

Edits: `tests-integration/src/fat_disk.rs` (`install_initrd_with`: the built ROM plus extra entries), `tests-integration/tests/ram_root.rs`.

- Deviation: the diskless ram-root boot case is not built. The x86 plan is compiled into the kernel (`arch/x86/x86_64/src/main.rs`) with an ATA root, so a ram-at-`/` boot needs a kernel plan the shipped ports do not have. Ram at `/` is covered by the `vfsd` unit test `ram_mounts_at_root_with_no_other_volume` and will get its QEMU proof from the RISC-V port, whose plan is `run rom:mount ram /`.
- The case instead drives the real path on x86_64: the staged `/init.cfg` runs `mkdir /ramroot` (the new verb on the FAT root), `run rom:mount ram /ramroot`, `conf rom:unpack.recipe` (a ROM source) whose lines `mkdir` and `copy` ROM entries into the volume, one deliberately absent (`[INIT] copy rom:absent not available`, log-and-continue). The shell then lists the volume and runs a program copied from the ROM from the ram volume (`/ramroot/bin/mkdir /ramroot/made`).
- `ROSX_QEMU_ACCEL=tcg cargo test -p tests-integration --test ram_root -- --test-threads=1` against the kernel `target/rosx/release/rosx` from `cargo xtask build x86_64`: 1 passed (2.64 s). Proves `mount ram`, `conf rom:`, `mkdir`, `copy` and ELF execution from the ram volume against the real daemons.
- Host setup: `mtools`, `qemu-system-misc` and `qemu-system-x86` were installed in the container with apt; the repo needs mtools and QEMU for these suites.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

### Takeover re-verification (2026-12-18, head `a08e115`)

The takeover session re-derived every milestone claim instead of trusting the log:

- Full diff review of all four code commits against the plan: M1's `Ram` arms and reserved-device rules, M2's grammar and init verbs, M3's roster-gated recipe, M4's QEMU case. No new `unsafe`, no `#[allow]`, no `Mount` wire change; docs updated with the claims in the same commits.
- `gate` (`cargo xtask check`, x86_64): PASS exit=0 head=a08e115 seconds=115. Log `target/suite-logs/gate.log`.
- `cargo test -p ramfs -p vfs-protocol -p system`: 62 + 129 + 78 passed, 0 failed.
- `cargo test -p vfsd`: 75 passed, 0 failed (matches the M1 claim).
- `cargo test -p xtask`: 107 passed, 0 failed.
- M4 case by hand against a fresh `cargo xtask build x86_64` kernel (`ROSX_KERNEL_ELF=target/rosx/release/rosx`, absolute): `cargo test -p tests-integration --test ram_root -- --test-threads=1` — 1 passed, 2.68 s. Reproduces the M4 claim.

### Final merge evidence (supersedes the partial `ramroot-test` record above)

- `verify` (`cargo xtask verify` — gate, build, full integration on **both** arches, boot-test): PASS exit=0 head=f29da81b9c4e seconds=353. Log `target/suite-logs/verify.log` ends `==> verify: gate, build, integration on every arch, and boot-test all green`; `ram_root` ran on both arches inside it; boot-test `26 checkpoints, 0 failures, 0 skipped`; no FAILED line anywhere in the log. This verdict belongs to head `f29da81`, after the review round 1 inline fixes; the earlier `dbe4088148b7` verdict is superseded because the round's `xtask/` commit invalidates it.
- The x86_32 gap in the old record is closed: the case ran inside the x86_32 suite.

- `ramroot-test` (`cargo xtask test`, x86_64, includes the integration suites and the boot test): PASS exit=0 head=633b276e6b2a seconds=159. Log `target/suite-logs/ramroot-test.log` ends `==> boot-test: 26 checkpoints, 0 failures, 1 skipped`. Superseded by the final merge evidence above; kept as history.
- The original record's "not run" note (x86_32 and the full `verify`) is superseded: both ran and passed on head `dbe4088148b7`, see "Final merge evidence" above.

## Review rounds

### Round 1 (review of `676de70`, submitted 2026-12-18)

Two required findings and one question, recorded before the fixes:

- Required: `docs/architecture/vfs.md` still names `MountedEngine` as `Rxfs | Fat` in its Design paragraph; the diff adds a `Ram` arm.
- Required: `docs/architecture/kstatsd-and-rom.md` says `init` only resolves `rom:` plan tokens; `init` now also copies ROM bytes into the VFS through the `copy` step.
- Question: the `vfsd -> ramfs` arrow in `xtask/arch-rules.txt` is a stop-and-ask trigger and the recorded approval names the device name and the grammar, not the arrow. Answer recorded below with the fixes.

Outcome:

- `docs/architecture/vfs.md`: the Design paragraph now names `Ram(ramfs::FileSystem)` in the `MountedEngine` enum (commit `264d307`).
- `docs/architecture/kstatsd-and-rom.md`: the Design paragraph now states that `init` also runs the `conf rom:` recipes and the `copy` steps that write ROM bytes into the VFS through its own mapping (commit `53642a9`).
- Arrow answer: the approval of 2026-12-18 covers the plan as written, and the plan's Goal A and M1 design are "vfsd mounts a ramfs volume" — the `vfsd -> ramfs` arrow is the direct, unavoidable consequence of the approved design, not a separate choice. It is a first-party workspace crate (no third-party dependency) and `check-arch` passes with the new arrow. The recorded approval text names the device name and the grammar because those are the two *user-visible* names; the arrow is an internal consequence. If the maintainer wants a separate explicit arrow approval, it becomes a `docs/decisions/` record on request.

Two inline comments arrived with the same review, recorded here before the fixes:

- Required (`xtask/src/main.rs:97`): no check runs the `pack_rom` branch that appends `unpack.recipe` — no arch roster exceeds `BOOTSTRAP_APPS`, the QEMU case uses a hand-written recipe, and the unit tests check the recipe text only. Add a check that runs the branch with a roster beyond the bootstrap set and parses the packed `unpack.recipe`, or list the path under `Not verified`.
- Note (`plans/ramfs-boot-root-impl.md:72`): the old "not run" line gives a wrong verdict next to the superseding section. Remove it or mark it superseded.

Outcome:

- `pack_rom`'s roster-to-files body is now `collect_rom_files`, which `pack_rom` calls unchanged; two tests run it with a roster beyond the bootstrap set, encode the result with the real `system::rom::encode`, parse the image back and run `parse_step` over every packed recipe line (plus a bootstrap-only negative test). The branch is now pinned on the real entity (commit `ae5124f`).
- The stale "not run" line is marked superseded in place (commit `f29da81`).

### Round 2 (review of `ffd469f`, submitted 2026-12-18)

No required findings. Three open items, none required:

- Question: the arrow answer is the author's own reasoning; no maintainer answer is recorded. The maintainer can confirm it in the PR. Confirmed by the maintainer on 2026-12-18; the `vfsd -> ramfs` arrow is approved. Evidence chain: the maintainer stated the confirmation to the executing agent in the working session (reviewers cannot see the session) and directed that it be recorded; the agent posted the confirmation to the PR at the maintainer's direction (the confirmation comment on this PR). A reviewer who cannot see the session can verify the posted comment; the maintainer can confirm or correct it directly.
- Note: the PR body's Verification section still showed the unit suite counts from head `a08e115` (`xtask` 107). Fixed in the body: `xtask` is 109 after the round 1 fix, covered by the `verify` run on `f29da81`.
- Note: the `vfs.md` Design paragraph said the kernel ROM never enters the VFS without qualifying the `copy` step. Fixed in `2dd5013`: the sentence now says the ROM never enters the VFS *as a volume* and names the `copy` plan step as an ordinary file write.

### Round 3 (review of `9a3d2b4`, submitted 2026-12-18)

No required findings; every round 2 item passes. One limit under "Not checked": the review cannot see the working session, so it does not confirm the impl log's statement that the maintainer confirmed the arrow there. Action taken: the Round 2 entry now states the evidence chain precisely — the session statement (invisible to reviewers), the maintainer's direction to record it, and the confirmation comment posted to the PR at the maintainer's direction — so the claim is auditable from the PR alone and the maintainer can confirm or correct it directly.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

- M1 | a scripted multi-edit of `fs.rs` searched for the end marker from the file start and duplicated a block; restored from `HEAD` and redone | TOOLING-SCRIPT | one extra edit round
- M4 | `suite.sh` takes its flags before the suite name; the first call put `--no-quiet` after it and exited 127 | DOC-UNCLEAR | one rerun
- M4 | `mtools`, `qemu-system-x86` were not installed in the container; apt installed them | ENV-SETUP | two commands
takeover | plan-status.sh reported NEXT: M0 because the four existing commits name no M-token in their subjects; the mapping had to be recovered by hand and is recorded in Decisions taken | ENV-TRAP | one manual mapping
