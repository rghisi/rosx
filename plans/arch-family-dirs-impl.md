# Arch family directories — implementation evidence log

Parent document: `plans/arch-family-dirs.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0 finding (deviation, to fix in the M1+M2 commit): two functional files the plan's "Today" list does not name also gain one level — `arch/x86_64/gdb-init.gdb` (`symbol-file ../../target/rosx/debug/rosx`) and `arch/x86_32/echo-stress.py` (`WORKSPACE_ROOT = SCRIPT_DIR/../..`). Both compute repo-root-relative paths and break after the move; they are not caught by the M2 item 4 stale-path scan (which keys on `arch/x86[-_]` literals). Fixed alongside `debug-qemu.sh` and `run.sh` in the move commit, because a moved tool that silently points at the wrong path is worse than a stale doc.

## Milestones

### M0 — pin the behaviour

No file moved. Head: `e94c1666d76e` (branch `claude/nifty-johnson-cyfywx`, base `main@d4d6b8c`).

1. Gate: `suite.sh check-m0 cargo xtask check` → **PASS check-m0 exit=0 head=e94c1666d76e seconds=158**. Proves the plan starts from a green head.

2. Before set:
   - `git ls-files arch | wc -l` → **94** (matches the plan; full list saved while collecting, re-derivable from this head).
   - `cargo metadata --no-deps --format-version 1 | jq -r '.packages[].manifest_path' | sort` lists exactly these eight arch members: `arch/x86_32`, `arch/x86_64`, `arch/x86-bootloader/{common,stage2,fake-kernel-32,fake-kernel-64}`, `arch/x86-generic`, `arch/x86-runner`. `arch/x86-86box` is not a crate, as the plan says.

3. Unverified claims settled:
   - **Target specs:** `grep -rn --exclude-dir=target --exclude-dir=.git -E 'rosx(-i486)?(-user)?\.json' .` (minus `plans/`, `docs/decisions/`, `.opencode/runs/`) shows the readers are exactly the path constants `xtask/src/arch.rs:24,25,36,37`, `xtask/src/boot_image.rs:35`, `xtask/src/check_arch.rs:8` and `tests-integration/src/arch.rs:47,48`, plus the two per-arch `.cargo/config.toml` files that name the spec **bare** (`rosx.json`, `rosx-i486.json`) and move with their directory — no change. Doc mentions (`AGENTS.md`, `docs/architecture/{boot-media-and-harness,486-baseline}.md`, `tests-integration/README.md`, `arch/x86-bootloader/README.md`) are M3 text. **Settled: the four code files are the only readers M2 must change.**
   - **Computed paths:** `grep -rnI --exclude-dir=target --exclude-dir=.git -E '\.\./|dirname|BASH_SOURCE|arch/\*' arch .githooks .claude .github xtask tests-integration` classified:
     - Cargo `path =` deps climbing out of `arch/` (+1 level in M1): `arch/x86_64/Cargo.toml` (8 deps), `arch/x86_32/Cargo.toml` (7), `arch/x86-generic/Cargo.toml` (1), `arch/x86-runner/Cargo.toml` (1), bootloader `common`/`stage2`/`fake-kernel-32`/`fake-kernel-64` (2–5 each). Sibling deps (`../x86-generic`, `../common`) stay.
     - `../arch/x86-runner` in `xtask/Cargo.toml` and `tests-integration/Cargo.toml` → `../arch/x86/x86-runner`.
     - Scripts one level deeper in M1: `arch/x86_{32,64}/run.sh` (`REPO_ROOT` up three levels), `arch/x86_64/debug-qemu.sh` (`../../target`), and the two files the plan missed — `arch/x86_64/gdb-init.gdb` and `arch/x86_32/echo-stress.py` (see Decisions taken). `arch/x86_64/DEBUG_SETUP.md` mentions are M3 text.
     - `.claude/skills/**` `dirname` uses are self-contained (resolve siblings inside the skill dir); no skill names a computed arch path. `.githooks/pre-commit` names no arch path. No `arch/*` glob reader exists. **Settled.**
   - **Size and hash baseline** (commands: `cargo xtask build x86_64`, `cargo xtask build x86_32`, then `size -A` and `sha256sum`):
     - x86_64 kernel `target/rosx/release/rosx`: `.text 225673`, `.rodata 9989`, `.data 8216`, `.got 1296`, `.bss 70344`, total 315518.
     - x86_32 kernel `target/rosx-i486/release/rosx-x86_32`: `.text 177819`, `.rodata 8149`, `.eh_frame_hdr 20`, `.eh_frame 48`, `.got 72`, `.data 4552`, `.got.plt 12`, `.bss 67964`, `.comment 148`, total 258784.
     - sha256 `target/rosx-boot-disk.img`: `bce2c2cf441e577c8894fa8c72147ca9c311dda19ee7bd63b5d157aefca13fca`
     - sha256 `target/rosx-i486-boot-disk.img`: `d175eab4d687dea7cd18b654a423f196a261c062a695b49058d57dc319813bb7`
     - sha256 `target/rosx-user/rom.img` (INITRD.BIN, x86_64): `1459fb3f90e675ce40b738c1f646afc467f1816acc2ae35469359016a90f556f`
     - sha256 `target/rosx-i486-user/rom.img` (INITRD.BIN, x86_32): `9e58fbde3c3b26a45f7eaef73e0007c9c22377ef2e569fbc10bb7ffb31cf8213`
     - Boot-disk hashes are a same-build baseline only (FAT stamps change per build); the rom.img hashes are the ones V must reproduce exactly.

4. Test passes (counts for the V comparison):
   - `suite.sh test-skip-integration-m0 cargo xtask test --skip-integration` → PASS exit=0 head=e94c1666d76e seconds=12 (DIRTY-TREE: this impl log was being edited mid-run; docs-only delta, head unchanged). **2108 unit tests passed, 0 failed** across 63 targets.
   - First x86_64 pass (`test-full-x86_64-m0`) → FAIL exit=101 seconds=129: one case, `fat_partition_flow::fat_partition_mounts_by_autodetection_and_survives_reboot`, timed out waiting for the prompt with an empty capture. An isolated rerun failed once more; a third isolated run **passed in 8.56 s**. This is the catalogued intermittent class (`plans/integration-flakiness-assessment-2026-11-20.md`: "fat_partition_flow timed out once … passes in isolated reruns"); no code changed between runs, and no arch path was touched, so it is not a move regression. The cargo target aborted at that failure, so the counts were incomplete; the full pass was rerun.
   - `suite.sh test-full-x86_64-m0-retry env ROSX_ARCH=x86_64 cargo xtask test` → PASS exit=0 head=e94c1666d76e seconds=177. **2214 tests passed, 0 failed** across 101 targets (2108 unit + 106 integration).
   - `suite.sh test-full-x86_32-m0 env ROSX_ARCH=x86_32 cargo xtask test` → PASS exit=0 head=e94c1666d76e seconds=179. **2214 tests passed, 0 failed** across 101 targets.

5. Baseline: `git show HEAD:xtask/style-baseline.txt | grep -c 'arch/x86'` → **15** (matches the plan). `grep -n x86 xtask/irq-mask-allowlist.txt` → no match (confirms M2 item 3; the allowlist is left alone).

### M1 + M2 — the move, the constants and the gate data (one commit)

M1 and M2 are one commit by the plan: the tree must not sit between them with a red gate. Commit: `0528f9d`.

Edits:

- `git mv arch/x86_64 arch/x86_32 arch/x86-generic arch/x86-runner arch/x86-bootloader arch/x86-86box arch/x86/` (after `mkdir arch/x86`).
- Root `Cargo.toml`: the eight members re-keyed to `arch/x86/<dir>`.
- `path =` deps one level deeper: `arch/x86/x86_64/Cargo.toml`, `arch/x86/x86_32/Cargo.toml`, `arch/x86/x86-generic/Cargo.toml`, `arch/x86/x86-runner/Cargo.toml` (`../../` → `../../../`) and the four bootloader crates (`../../../` → `../../../../`); sibling deps (`../x86-generic`, `../common`) untouched. `xtask/Cargo.toml` and `tests-integration/Cargo.toml`: `../arch/x86-runner` → `../arch/x86/x86-runner`.
- Scripts: `debug-qemu.sh` and `gdb-init.gdb` (`../../target` → `../../../target`), both `run.sh` (`REPO_ROOT` up three levels; `$REPO_ROOT/arch/x86-runner/` → `$REPO_ROOT/arch/x86/x86-runner/` — a literal the M0 computed-path scan had already classified), `echo-stress.py` (workspace root three levels up). The last two are the files the plan missed (Decisions taken).
- M2 constants: `xtask/src/arch.rs` (4), `xtask/src/boot_image.rs` (4), `xtask/src/check_arch.rs` (2 in one array), `xtask/src/check_style.rs` (`HAZARD_ROOTS` and the three test fixtures), `tests-integration/src/arch.rs` (4). Literal edits only, no new abstraction — the plan's default.
- `xtask/style-baseline.txt`: re-keyed by hand. `cargo xtask check-style --update-baseline` **refused** the rename: it reads the new keys as fresh 0-baselines and the comments/allow ratchet refuses any rise, rename or not. The 15 entries were rewritten with the one sed the plan allows and verified a pure path rewrite: `diff <(git show HEAD:xtask/style-baseline.txt | sed -E 's#arch/x86([-_][a-z0-9]+)#arch/X\1#g') <(sed -E 's#arch/x86/x86([-_][a-z0-9]+)#arch/X\1#g' xtask/style-baseline.txt)` printed nothing; `check-style` then exited 0 with every count identical. No `docs/decisions/` record: nothing rose.
- `xtask/irq-mask-allowlist.txt` untouched (no x86 path, confirmed at M0).

Gate:

- `suite.sh check-m1m2 cargo xtask check` → PASS exit=0 head=97166391ea1f seconds=19 (DIRTY-TREE: the move itself was the uncommitted delta; docs-only delta elsewhere). Green.
- `cargo metadata --no-deps --format-version 1` OK; `git diff -- Cargo.lock` empty — no package name or version moved.
- `cargo xtask build x86_64` and `cargo xtask build x86_32` both wrote their unified boot disks.
- Stale-path scan `git grep -nE 'arch/x86[-_]' -- . ':!plans' ':!docs/decisions' ':!.opencode/runs'` prints only M3 files: `AGENTS.md`, the two `cpu.rs` comments (M3's authority is this scan, so the comments join the list), `DEBUG_SETUP.md`, `x86-86box/README.md`, `x86-bootloader/README.md`, `subsystem-map.tsv`, `docs-for.sh`, `docs/{app-elf-size-investigation,rules-ledger}.md`, `docs/architecture/{486-baseline,boot-media-and-harness,real-hardware-x86_32}.md`, `docs/rationale/x86_32-{context-switch,int80-entry}.md`, two `docs/todo/` files, `.claude/skills/design-review/*`, `.opencode/agent/coder.md`, `.idea/{rosx.iml,runConfigurations/Run_rosx.xml}`, `tests-integration/README.md`.
- No new `unsafe` token: nothing for `new-unsafe.sh` to record (the move adds no code).

### M3 — live docs, skills and tooling text

Edits: every file the M2 item 4 scan printed, path literals re-keyed with the same one sed (`arch/x86<dir>` → `arch/x86/x86<dir>`):

- `AGENTS.md`: the four scanned lines, the workspace-layout sentence (`arch/<family>/*`), the hardware-abstraction bullet, and the new family paragraph (code, target specs and boot chain under `arch/<family>/`; family-shared crate `<family>-generic`).
- `docs/architecture/boot-media-and-harness.md`: the two scanned lines and the same family paragraph.
- `docs/architecture/{486-baseline,real-hardware-x86_32}.md`, `docs/rationale/x86_32-context-switch.md`, `docs/app-elf-size-investigation.md`, `docs/rules-ledger.md` (the live path cell only; the dated rule text untouched), the two `docs/todo/` files, `tests-integration/README.md`.
- Moved-directory text: `arch/x86/x86-86box/README.md`, `arch/x86/x86-bootloader/README.md`, `arch/x86/x86_64/DEBUG_SETUP.md`, and the stale-path comment in `arch/x86/x86_64/src/cpu.rs`.
- Tooling: `.claude/skills/design-review/references/subsystem-map.tsv` (5 rows) and `scripts/docs-for.sh` (the two trigger regexes), `.opencode/agent/coder.md`, `.idea/rosx.iml`, `.idea/runConfigurations/Run_rosx.xml`.

**Deviation (usrlib false positive):** two remaining scan hits are *not* arch-directory references and were left as they are: `arch/x86/x86_32/src/cpu.rs:144` and `docs/rationale/x86_32-int80-entry.md:7` both name `usrlib/src/arch/x86_32.rs`, a path that did not move and is correct. Rewriting them would create a false reference. The scan's literal "prints nothing" is therefore met modulo `usrlib/src/arch/…`: the refined check `git grep -nE 'arch/x86[-_]' -- . ':!plans' ':!docs/decisions' ':!.opencode/runs' | grep -v 'usrlib/src/arch/'` prints nothing.

Gate:

- Refined stale-path scan: prints nothing (only the two usrlib lines above remain, by design).
- `docs-for.sh` runs (synthetic one-file commits against the branch head, via a scratch index — no branch moved): a diff touching `arch/x86/x86_32/src/cpu.rs` lists `486-baseline.md`, `real-hardware-x86_32.md`, `scheduling-and-interrupts.md` and fires the 486-floor trigger; a diff touching `arch/x86/x86-bootloader/stage2/src/entry.rs` additionally lists `boot-media-and-harness.md`. Same docs as before the move: the re-keyed map keys match the same files.
- `suite.sh check-m3 cargo xtask check` → PASS exit=0 head=0528f9d2f4ce seconds=17 (DIRTY-TREE: the M3 edits themselves). Green.

Commit: `55d5c8e`.

M0's commit is `9716639`. The plan branch had two plan commits before it (`c694ef3`, `e94c166`).

**Friction:** see the Friction log below (six events: the catalogued `fat_partition_flow` flake, two plan-inventory gaps caught by the M0 scans, the `--update-baseline` rename refusal, the usrlib scan false positive, and a host DNS failure that deferred every push until connectivity returned).

**Lesson:** applied on the maintainer's approval of 2026-12-15 ("Add the lesson"): the `record-unsafe-or-baseline-raise` skill gained a "Re-key a baseline for a path rename" section — `check-style --update-baseline` cannot re-key a pure path rename (new keys read as fresh 0-baselines and the comments/allow ratchet refuses any rise); a rename needs the manual sed plus the equivalence diff — and a `docs/rules-ledger.md` row. Landed in its own commit, separate from the move.

## V — merge evidence

`suite.sh verify cargo xtask verify` → **PASS verify exit=0 head=aa44abac668d seconds=342**. No STALE-HEAD, no DIRTY-TREE. Log: `target/suite-logs/verify.log`. "verify: gate, build, integration on every arch, and boot-test all green"; boot-test 26 checkpoints, 0 failures, 0 skipped.

Note: the commits after this verdict (`4d57199`, the PR-body note commit, and the approved-lesson commit) are docs-only; no code, gate data or `xtask/` file changed after `aa44aba`, so the verdict still belongs to the tree it describes.

Case counts: 4428 total passed, 0 failed = 2 × 2214 (2108 unit + 106 integration per arch) — equal to the M0 per-arch counts.

Size and hash table repeated after the move (commands as in M0 item 3; kernels and ROMs are the ones `verify` built):

- x86_64 `target/rosx/release/rosx`: `.text 225673` (same), `.rodata 10005` (**+16** from 9989), `.data 8216` (same size, address shifted +16), `.got 1296`, `.bss 70344`, total 315534 (+16).
- x86_32 `target/rosx-i486/release/rosx-x86_32`: `.text 177819` (same), `.rodata 8161` (**+12** from 8149), all other sections same size, total 258796 (+12).
- Attribution: the only size delta is `.rodata`, +4 bytes per embedded `file!()`/panic-location site (the path grew by `x86/`, 4 characters: 4 sites on x86_64, 3 on x86_32). No `.text`, `.data` or `.bss` change beyond the section shift. This is exactly the difference the plan predicts for a pure relocation.
- sha256 `target/rosx-user/rom.img` (INITRD.BIN): `1459fb3f90e675ce40b738c1f646afc467f1816acc2ae35469359016a90f556f` — **identical to M0**.
- sha256 `target/rosx-i486-user/rom.img` (INITRD.BIN): `9e58fbde3c3b26a45f7eaef73e0007c9c22377ef2e569fbc10bb7ffb31cf8213` — **identical to M0**. The user ELFs embed no moved path.
- Boot-disk hashes differ from M0 (`c62dddd0…`, `608cad5b…`) — expected: the FAT volume stamps every build; the plan pins the rom identity, not the disk.
- `Cargo.lock` unchanged across the whole branch (`git diff main...HEAD -- Cargo.lock` empty); `git diff -M main...HEAD --stat`: 122 files, of which 92 arch renames, and every sub-100% rename is a file M1–M3 edited (Cargo.tomls, scripts, READMEs, one comment).

## Review round 1 (2026-12-16, review of `7fbc1cd`)

Reviewer: rghisi, one required finding + one inline note.

- **Required:** rebase on `origin/main` (moved: PR #222 `aa245c2` + three commits); #222 added `arch/runner-core` and `arch/runner-registry` and edited the same path constants this PR re-keys; decide where the two family-agnostic crates live given the one-directory-per-family rule; re-run `cargo xtask verify` on the new head and refresh the PR body (the `aa44aba` verdict belongs to the old tree); correct the "future work" wording about `plans/runner-core-and-registry.md` (it merged); state which source records the `x86-runner` naming todo.
- **Note:** `plans/arch-family-dirs.md` header still says "planned … Nothing in this plan is built yet"; update to the executed state before merge.

Work:

- **Decision — the two family-agnostic crates stay directly under `arch/`.** `runner-core` (the platform treaty) and `runner-registry` (the name → runner mapping) belong to no family, so they cannot live inside `arch/<family>/`; moving them out of `arch/` is beyond this move plan. The family rule this PR introduced is qualified instead, in `AGENTS.md` and `docs/architecture/boot-media-and-harness.md`: family code lives under `arch/<family>/`, family-agnostic platform crates sit directly under `arch/`. The maintainer confirmed the placement on 2026-12-16 with a revisit trigger for the first non-x86 port: `docs/decisions/runner-crates-stay-directly-under-arch.md`.
- **Decision — the `x86-runner` naming todo is recorded by PR #222, not here.** #222 merged with the decoupling done: `xtask` and the harness select through the registry, and the residual coupling is recorded in `docs/todo/boot-disk-builder-is-x86-specific.md` and `docs/todo/runner-direct-kernel-and-capabilities.md`. The plan's "recorded as a todo" sentence pointed at #222's plan before it merged; those two todo files are the live record, and the PR body now names them.
- Rebased onto `origin/main` @ `aa245c2`+3. Conflicts resolved in `Cargo.toml` (members keep main's order, x86 entries re-keyed, runner entries untouched), `arch/x86/x86-runner/Cargo.toml` (main's `runner-core` dep re-keyed to `../../runner-core`, `anyhow` stays dropped), `xtask/src/arch.rs` (main's registry-driven `ArchSpec` wins; the old statics are gone), `tests-integration/src/arch.rs` (main's registry selection wins) and `xtask/style-baseline.txt` (main's `unsafe kernel 381` kept, arch entries re-keyed). The rebase also re-keyed literals #222 introduced after the original commit: the `PlatformFacts` tables and pin tests in `arch/x86/x86-runner/src/lib.rs`, `xtask/src/arch.rs` and `tests-integration/src/arch.rs`, `arch/runner-registry/Cargo.toml` (`../x86-runner` → `../x86/x86-runner`), `.claude/skills/qemu-integration-debugging/scripts/by-hand-env.sh` (the facts path), and #222's platform-runners paragraph in `boot-media-and-harness.md`.
- Plan header updated to the executed state (the review's inline note).
- Gate: `suite.sh check-rebase cargo xtask check` → PASS exit=0 head=59cb37671390 seconds=15 (clean tree).
- Merge evidence re-run: `suite.sh verify-rebase cargo xtask verify` → **PASS verify-rebase exit=0 head=59cb37671390 seconds=356**; "gate, build, integration on every arch, and boot-test all green"; boot-test 26 checkpoints, 0 failures; 4504 tests passed, 0 failed. The pre-rebase verdicts (`aa44aba` and the M0 tables) belong to the pre-rebase tree and are superseded for merge purposes; the M0 tables still pin the pre-rebase comparison, which proved the same relocation before `main` moved.
- Purity against the new base, measured, not assumed: `origin/main` @ `aa245c2` built in a scratch worktree, then compared against the rebased head's `verify` artifacts.
  - `INITRD.BIN` sha256 **identical to `main`'s** on both arches: `58022efd8d7492ed40f6794e7e78e354674dc0d69b6e836cf38e0cc8af72405a` (x86_64), `a19e4efe1c586d4e4c4b8e02a497a873192bcf6d5115a2dba7dc06fb4f2aaafb` (x86_32).
  - x86_64 kernel `size -A`: `.text 225865` (identical), `.rodata 10005 → 10021` (**+16 B**), `.data 8216` (identical size, +16 address shift), total +16 — the same 4-site attribution as the pre-rebase run (each embedded `file!()`/panic-location path grew by the 4-character `x86/`).
  - x86_32 kernel: `.text 177963` (identical), `.rodata 8165 → 8177` (**+12 B**), total +12 — the 3-site attribution.
  - `git diff -M origin/main...HEAD --stat`: 125 files, 92 arch renames; `git diff origin/main...HEAD -- Cargo.lock` empty.
  - The hashes differ from the M0 table because `main` moved under the branch (#223 changed the kernel, #226 changed the boot plan and `init`); the like-for-like baseline is `main`'s own build, above.

## Review round 3 (2026-12-17, merge conflict with main)

`main` moved twice more: #224 (`578913f`, the Platform trait at the boot seam — it touches files across every `arch/x86_*` directory, `.idea/*`, `AGENTS.md`, `xtask/src/check_style.rs`, `gdb-init.gdb`, two todo files and the runner crates) and #227 (`ecac1b0`, the bench-ab judge — `xtask/Cargo.toml`, `arch-rules.txt`, `style-baseline.txt`, `bench_baseline.rs`). GitHub reports the PR conflicting with `main`.

Work:

- Rebased onto `origin/main` @ `ecac1b0`. Two conflicts:
  - `xtask/style-baseline.txt` (the move commit): #224 lowered the kernel count to 380 (KConfig deletion); kept main's count and applied this branch's re-key. The comments and allow sections auto-merged clean.
  - `docs/rules-ledger.md` (the lesson commit): #224's final-newline row (2026-12-16) and this branch's baseline-rename row (2026-12-15) appended at the same spot; kept both, in date order.
- #224's and #227's changes to the moved directories came across the rename intact (`gdb-init.gdb`, `DEBUG_SETUP.md`, the `.cargo/config.toml`, the runner facts, `xtask/Cargo.toml`, `check_style.rs`); the stale-path scan prints nothing and `cargo metadata` resolves.
- #224's new final-newline gate caught this branch's own `docs/decisions/runner-crates-stay-directly-under-arch.md` (written before the gate merged): appended the newline; `check-style` then holds. The rule firing on this branch's file is the gate working, not a violation to argue with.
- Gate: green at the commit (the pre-commit hook ran the full `cargo xtask check`).
- Merge evidence: `suite.sh verify-round3 cargo xtask verify` → **PASS verify-round3 exit=0 head=ef0afac96e31 seconds=381**; "gate, build, integration on every arch, and boot-test all green"; boot-test 26 checkpoints, 0 failures; 4516 tests passed, 0 failed. The round-2 verdict (`59cb376`) belongs to the pre-round-3 tree and is superseded for merge purposes.
- Purity against the new base, measured: `origin/main` @ `ecac1b0` built in a scratch worktree, compared with the rebased head's `verify` artifacts.
  - `INITRD.BIN` sha256 **identical to main's** on both arches: `58022efd…` (x86_64), `a19e4efe…` (x86_32).
  - x86_64 kernel `size -A`: `.text` identical; `.rodata 9989 → 9997` (**+8 B**); `.data`/`.got`/`.bss` identical in size (addresses shifted by the rodata growth); total +8.
  - x86_32 kernel: `.text` identical; `.rodata 7793 → 7805` (**+12 B**); all other sections identical in size; total +12.
  - Attribution: `.rodata` only, +4 bytes per embedded `file!()`/panic-location site (2 sites on x86_64, 3 on x86_32 — the site count differs from the pre-round-3 run because #224 restructured kernel code; the per-site signature is the same 4-character `x86/` growth).
  - `git diff origin/main...HEAD -- Cargo.lock` empty.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | fat_partition_flow timed out on the first full x86_64 pass and one isolated rerun; third isolated run passed in 8.56 s (catalogued intermittent class) | ENV-TRAP | two rerun cycles, ~4 min
M1 | plan path inventory missed gdb-init.gdb and echo-stress.py; the M0 computed-path scan caught both before the move | PLAN-DEFECT | none after M0 scan
M2 | check-style --update-baseline refuses a pure rename: new keys read as fresh 0-baselines and the comments/allow ratchet refuses any rise; re-keyed by hand with the plan's equivalence diff | PLAN-DEFECT | one failed command, manual re-key
M3 | stale-path scan false-positives on usrlib/src/arch/x86_32.rs, which did not move; refined scan excludes it | PLAN-DEFECT | none, deviation recorded
M1-M3 | github.com DNS resolution failed on the host; all pushes blocked, commits local | ENV-TRAP | pushes deferred
M0 | quiet-host.sh prints 'awk: fatal: cannot use gawk builtin load' before its verdict; cosmetic, verdict still correct | ENV-TRAP | noise only
