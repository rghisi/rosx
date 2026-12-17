# Arch family directories — group every x86 directory under `arch/x86/`

> **Status:** executed (2026-12-16). Written against `main@d4d6b8c`; every milestone (M0, M1+M2, M3, V) is built and recorded in `plans/arch-family-dirs-impl.md`, rebased onto `origin/main` after PR #222 landed.
> **Origin:** the maintainer wants a top-level directory per architecture family before the next port (RISC-V). Discussion 2026-12-13: nest the six x86 directories, keep their names (including the `x86-` prefix), leave `plans/` and `docs/decisions/` history untouched.
> **Evidence base:** `Cargo.toml`, `arch/*/Cargo.toml`, `arch/*/build.rs`, `arch/*/*.sh`, `xtask/src/{arch,boot_image,check_arch,check_style}.rs`, `xtask/{Cargo.toml,arch-rules.txt,style-baseline.txt}`, `tests-integration/{Cargo.toml,src/arch.rs}`, `.github/workflows/*.yml`, `.claude/skills/design-review/`, a repo-wide grep for `arch/x86`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/boot-media-and-harness.md` first.

## Goal

A. Every x86 directory moves under `arch/x86/`, so `arch/` holds one directory per architecture family (`arch/x86` today, `arch/riscv` next).
B. Every path that names the old locations in live code, build scripts, gates, skills and docs follows the move.
C. The move is provably a pure relocation: git sees renames, package names are unchanged, and the built kernels differ only where a source path is embedded.

Nothing else changes: no ABI, no `system/` or `protocol/*` change, no new `unsafe`, no gate baseline raised, the 486 floor untouched, no crate renamed, no code moved between crates.

## Today

All six directories sit directly under `arch/` (94 tracked files):

| Now | Package | Role |
|---|---|---|
| `arch/x86_64` | `rosx-x86_64` | 64-bit kernel binary |
| `arch/x86_32` | `rosx-x86_32` | 32-bit (486 baseline) kernel binary |
| `arch/x86-generic` | `x86-generic` | width-independent x86 code |
| `arch/x86-runner` | `x86-runner` | boot-disk packing and QEMU runner, used by `xtask` and `tests-integration` |
| `arch/x86-bootloader` | `common`, `stage2`, `fake-kernel-32`, `fake-kernel-64` (+ `stage1` asm, `scripts/`) | chain boot |
| `arch/x86-86box` | none (docs, configs, MCP) | 86Box emulator integration |

Measured on `main@d4d6b8c` with `grep -rI --exclude-dir=target --exclude-dir=.git 'arch/x86'`:

- Live files outside `plans/` and `docs/decisions/` that name a moved path: the root `Cargo.toml`; `xtask/Cargo.toml`, `xtask/src/{arch,boot_image,check_arch,check_style}.rs` and `xtask/style-baseline.txt` (15 path-keyed entries); `tests-integration/{Cargo.toml,README.md,src/arch.rs}`; `arch/x86_32/{run.sh,src/cpu.rs}`; `arch/x86_64/{run.sh,DEBUG_SETUP.md,src/cpu.rs}`; `arch/x86-86box/README.md`; `arch/x86-bootloader/README.md`; `AGENTS.md`; `docs/rules-ledger.md`, `docs/app-elf-size-investigation.md`, `docs/architecture/{486-baseline,real-hardware-x86_32,boot-media-and-harness}.md`, `docs/rationale/x86_32-{context-switch,int80-entry}.md`, two `docs/todo/` files; `.claude/skills/design-review/references/subsystem-map.tsv` and `.../scripts/docs-for.sh`; `.opencode/agent/coder.md`; `.idea/rosx.iml` and `.idea/runConfigurations/Run_rosx.xml`.
- `plans/` and `docs/decisions/` hold about 40 mentions. They are history and stay as they are. `.opencode/runs/*.md` are run logs and stay too.
- Relative dependency paths that gain one `../`: `arch/x86_64/Cargo.toml` and `arch/x86_32/Cargo.toml` (`../../kernel`, `../../system`, `../../usrlib`, `../../protocol/*`), `arch/x86-generic/Cargo.toml` (`../../kernel`), `arch/x86-runner/Cargo.toml` (`../../fs/partition`), the bootloader's `stage2`, `common`, `fake-kernel-32` and `fake-kernel-64` (`../../../system`, `../../../fs/*`). Sibling paths (`../x86-generic`, `../common`) stay correct. `xtask/Cargo.toml` and `tests-integration/Cargo.toml` name `../arch/x86-runner`, which becomes `../arch/x86/x86-runner`.
- `arch/x86_64/debug-qemu.sh` holds `../../target/...`; `arch/x86_{32,64}/run.sh` compute `REPO_ROOT` as `$SCRIPT_DIR/../..`. Both gain one level.
- `build.rs` in both kernel crates uses `CARGO_MANIFEST_DIR`, so it needs no change. `include_str!` uses crate-relative names (`boot.S`) and needs no change.
- `xtask/arch-rules.txt` is keyed by package name, not path.
- The two CI workflows name no `arch/` path.
- `.cargo/config.toml` names target triples, not paths (`rosx-user`, `rosx-i486-user`).
- **Unverified:** that the custom target specs (`rosx.json`, `rosx-i486.json`, ...) are only ever reached through the path strings in `xtask/src/arch.rs`, `xtask/src/boot_image.rs`, `xtask/src/check_arch.rs` and `tests-integration/src/arch.rs`. Settled at M0 with `grep -rn 'rosx.*\.json'`.
- **Unverified:** that no other script, skill or hook resolves these directories by a computed path (for example `dirname`, `..` or a glob such as `arch/*`). Settled at M0 with the scan below.
- **Unverified:** that the kernel binaries differ after the move only by embedded `file!()`/panic-location strings. Settled at V by section-level comparison (see M0 and V).

## Design

Target layout, names unchanged, one more level:

```
arch/x86/x86_64         arch/x86/x86-generic     arch/x86/x86-bootloader
arch/x86/x86_32         arch/x86/x86-runner      arch/x86/x86-86box
```

- **Moves use `git mv`**, one commit per milestone, so history and blame follow (`git log --follow`).
- **Package names do not change.** `Cargo.lock` stays byte-identical. This is why the plan stays inside M1's path edits and needs no `use` change.
- **Principle "translation lives at the boundaries":** the only place that knows where an arch lives is its path constant. Today those constants are scattered over four files. M2 moves no logic but makes each constant derive from a single `ARCH_ROOT`-style prefix **only if** that is a smaller diff than literal edits. The default is literal edits, with no new abstraction in this plan. A shared constant is a design choice that can wait: `plans/runner-core-and-registry.md` (PR #222) records it, with the default "literal edits now".
- **Invariants touched:** `AGENTS.md` says "The workspace layout is `Cargo.toml` plus the directory names". That sentence gains the family level; no invariant in `docs/architecture/` changes. `kernel/` still depends only on `system`; the dependency arrows in `xtask/arch-rules.txt` do not move because they are keyed by package.
- **Gate baselines:** `xtask/style-baseline.txt` is keyed by file path, and `check-style` keys `unsafe` counts per crate directory. The 15 `arch/x86…` entries are re-keyed to the new paths with identical counts. This is a rename, not a ratchet raise, so no `docs/decisions/` record is needed. If `--update-baseline` reports any count change, stop: it means a file was edited, not just moved. Load `record-unsafe-or-baseline-raise` before touching the file.
- **Design-review inputs for the executor:** `docs/architecture/boot-media-and-harness.md`, `docs/architecture/486-baseline.md` (pinned target specs, `PINNED_TARGET_SPECS`), and `design-review` sections 4 and 7 for the arch paths.
- **Decisions that can wait:** none block this plan. The `xtask`/`tests-integration` dependency on the crate name `x86-runner` is a seam a RISC-V port will need; it is out of scope and recorded as a todo.

## Milestones

### M0 — pin the behaviour
No file moves. Record on the unchanged head, in `plans/arch-family-dirs-impl.md`:

1. `cargo xtask check` passes (through the `xtask-verify` skill).
2. `git ls-files arch | wc -l` is 94 and `cargo metadata --no-deps --format-version 1 | jq -r '.packages[].manifest_path'` lists every `arch/...` member. Save both lists in the evidence log as the "before" set.
3. Settle the three **Unverified:** claims above:
   - `grep -rn --exclude-dir=target --exclude-dir=.git -E 'rosx(-i486)?(-user)?\.json' .` lists every reader of a target spec; each is a path constant that M2 must change.
   - `grep -rnI --exclude-dir=target --exclude-dir=.git -E '\.\./|dirname|BASH_SOURCE|arch/\*' arch .githooks .claude .github xtask tests-integration` lists every relative or computed path; classify each as unaffected (sibling), one level deeper, or other.
   - Build `cargo xtask build x86_64` and `cargo xtask build x86_32` and record, per arch, the sizes of the kernel ELF sections (`size -A` on the release kernel) and the sha256 of `target/rosx-boot-disk.img` and `INITRD.BIN`. Pair each number with the command that produced it.
4. Run `cargo xtask test --skip-integration` and one `cargo xtask test` pass per arch; record the case counts, so V can compare like with like.
5. Save the baseline of `xtask/style-baseline.txt` (`git show HEAD:xtask/style-baseline.txt | grep -c 'arch/x86'`, expected 15).

Gate: `cargo xtask check` green on the unchanged head; the before-set, the three settled claims and the size and hash table are in the evidence log.

### M1 — move the directories and keep Cargo resolving
1. `mkdir arch/x86`; `git mv arch/x86_64 arch/x86_32 arch/x86-generic arch/x86-runner arch/x86-bootloader arch/x86-86box arch/x86/`.
2. Root `Cargo.toml`: every `arch/<dir>` member (and the four `arch/x86-bootloader/*` members) becomes `arch/x86/<dir>`. `default-members` names no arch path.
3. One more `../` in each `path =` dependency that climbs out of `arch/` (list under **Today**), and `../arch/x86-runner` becomes `../arch/x86/x86-runner` in `xtask/Cargo.toml` and `tests-integration/Cargo.toml`. Leave sibling paths alone.
4. `arch/x86/x86_64/debug-qemu.sh`: `../../target` becomes `../../../target`. `arch/x86/x86_{32,64}/run.sh`: `REPO_ROOT` goes up three levels, not two.
5. `Cargo.lock` must not change. If it does, a package name or version moved: find the cause, do not accept the diff.

Gate: `cargo metadata --no-deps --format-version 1 >/dev/null` succeeds; `cargo check -p xtask` succeeds; `git diff -M --stat HEAD~1` shows the six directories as renames and `git diff HEAD~1 -- Cargo.lock` is empty. The tree may fail `cargo xtask check` here because the path constants are not updated yet; M1 and M2 are therefore **one commit** (the plan's PR must have a green gate at every commit).

### M2 — path constants, gate data, tooling (same commit as M1)
1. `xtask/src/arch.rs`, `boot_image.rs`, `check_arch.rs`, `check_style.rs` (`HAZARD_ROOTS` and the two test fixtures), and `tests-integration/src/arch.rs`: each `arch/x86…` literal gains the `x86/` level. `docs-for.sh` and `subsystem-map.tsv` follow in M3.
2. `xtask/style-baseline.txt`: re-key the 15 entries with `cargo xtask check-style --update-baseline` (it refuses any `comments` or `allow` raise, and may not raise `unsafe` here). The diff must be a pure path rewrite; verify with `diff <(sed 's|arch/x86|arch/X|' old) <(sed 's|arch/x86/x86|arch/X|;s|arch/x86/|arch/X|' new)` or equivalent.
3. `xtask/irq-mask-allowlist.txt` names no `x86` path (`grep -n x86 xtask/irq-mask-allowlist.txt` printed nothing on `main@d4d6b8c`); confirm the same at M0 and leave it alone.
4. The stale-path scan used as the M3 gate: `git grep -nE 'arch/x86[-_]' -- . ':!plans' ':!docs/decisions' ':!.opencode/runs'` must print nothing.

Gate: `cargo xtask check` green; `cargo xtask build x86_64` and `cargo xtask build x86_32` succeed; `git diff HEAD~1 -- xtask/style-baseline.txt` shows only rewritten paths with unchanged counts; the stale-path scan prints only the files M3 still has to touch.

### M3 — live docs, skills and tooling text
Update every file the scan in M2 item 4 still prints: `AGENTS.md` (workspace layout sentence and the toolchain note on target specs), `docs/architecture/{486-baseline,real-hardware-x86_32,boot-media-and-harness}.md`, `docs/rationale/x86_32-*.md`, `docs/app-elf-size-investigation.md`, `docs/rules-ledger.md` (only the live-path cells, not the dated rule text), the two `docs/todo/` files, the `README.md`s under the moved directories and `tests-integration/README.md`, `.claude/skills/design-review/references/subsystem-map.tsv` and `scripts/docs-for.sh`, `.opencode/agent/coder.md`, `.idea/rosx.iml` and `.idea/runConfigurations/Run_rosx.xml`. Add one paragraph to `AGENTS.md` and `docs/architecture/boot-media-and-harness.md` stating the rule for a new family: its code lives under `arch/<family>/`, and the family-shared crate is named `<family>-generic`. Do not invent more structure.

`docs-for.sh` is a gate-like tool: run `bash .claude/skills/design-review/scripts/docs-for.sh` against a diff that touches `arch/x86/x86_32/src/cpu.rs` and against one that touches a bootloader file, and record that it still lists `486-baseline.md` and `boot-media-and-harness.md`.

Gate: the stale-path scan from M2 item 4 prints nothing; `cargo xtask check` green; the two `docs-for.sh` runs list the same docs as before the move.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head: the gate, full integration on both arches, boot-test. Then repeat M0 item 3's size and hash table and compare:

- `Cargo.lock` is unchanged, and `git diff -M main...HEAD --stat` shows the six directories as 100% renames except the files M1–M3 list.
- Per-arch kernel section sizes: report any difference with section-level attribution. A difference is expected only where `file!()`/panic locations embed the path (a few bytes of `.rodata` per site); anything else is a finding to explain before merge. `INITRD.BIN` (user ELFs) must be identical unless an app embeds a path.
- Integration case counts equal the M0 counts.

## Out of scope

- The RISC-V port, including its `arch/riscv/` crates, target specs and boot chain.
- Decoupling `xtask` and `tests-integration` from the crate name `x86-runner`, and a per-family runner trait: `plans/runner-core-and-registry.md` (PR #222).
- Rewriting `plans/`, `docs/decisions/` or `.opencode/runs/` for the new paths. They record what was true when written.
- Renaming any package or directory beyond the one-level nesting.
