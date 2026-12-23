# Memory model seam — implementation evidence log

Parent document: `plans/memory-model-seam.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The takeover merged `origin/main` (`055c5d03`, PR #245) into the branch first (merge `91f8b7a8`): the plan's prerequisite reading — `plans/mmu-roadmap.md` and `docs/architecture/memory-models.md` — only exists there, and the branch's earlier merge of main predated it. No code change; the merge touched no file this plan edits.
- The `mem` capture per port used a disposable integration test (`tests-integration/tests/zz_m0_mem_capture.rs`, driven by `ROSX_ARCH` + `ROSX_KERNEL_ELF`, printing the report after boot). It was deleted before the M0 commit, after the pattern of `plans/memory-tiers-results.md` (disposable harness, never committed).

## Milestones

### M0 — pin the behaviour

**Unverified items, settled by reading on `91f8b7a8` (no code change):**

- What `cargo xtask check` builds and tests (`xtask/src/main.rs`): `gate_stages` (check-style, check-arch, check-skills, check-help, skill-smoke, then check-isa which builds the x86_32 user apps and kernel) → `cargo test --workspace --exclude tests-integration -- --test-threads=1` after `build_apps` + `pack_rom` for x86_64 → `cargo test -p tests-integration --lib`. A new crate is built and unit-tested only when it is a workspace member: the root `Cargo.toml` `members` list is explicit (only `protocol/*` is a glob), so `memory/flat` must be listed there. `check-arch` (`xtask/src/check_arch.rs`) fails in both directions — every workspace crate needs a rule in `xtask/arch-rules.txt` and every rule must name a workspace crate — so M2 adds `memory-flat: kernel system` there.
- PR #216 and #219 (static dispatch `Platform`): **both still open, neither merged** (`gh pr view`). `Platform` is today the associated-type trait (`type Cpu`, `type ElfArch`, `type PortIo`, `type Algorithm`, `const IO_POOL`), and `Kernel::new<P: Platform>` boxes each into a `&'static dyn` (`kernel/src/kernel.rs:63`). The plan's `type Memory: MemoryModel` rides this shape unchanged; if #216 or #219 lands first, it edits the same three files and this plan rebases on it.

**Baseline measurements at head `91f8b7a8`, unchanged code** (the tree the gates below ran on):

- Release kernel sizes (rebuilt with the xtask's own command — `cargo build --release -p <pkg> --target <spec> -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`; file bytes from `stat`, sections from `size -A`, log `/home/ghisi/tmp/opencode/pr247/m0-sizes.txt`):
  - x86_64 `target/rosx/release/rosx`: 1 442 936 B; `.text` 265 934, `.rodata` 10 862, `.data` 8 776, `.bss` 70 344.
  - x86_32 `target/rosx-i486/release/rosx-x86_32`: 327 996 B; `.text` 208 475, `.rodata` 8 298, `.data` 4 868, `.bss` 67 964.
  - riscv64 `target/rosx-riscv64/release/riscv64`: 441 248 B; `.text` 168 942 (+ `.text.init` 156), `.rodata` 8 651, `.data` 8 776, `.bss` 216, `.stack` 65 536.
- `mem` after boot to the shell prompt, one `mem` at the prompt (disposable harness above):
  - x86_64: used 1 749 KiB (1%), free 127 794, total 129 544, largest free 126 683, free blocks 47.
  - x86_32: used 1 467 KiB (1%), free 128 160, total 129 628, largest free 127 062, free blocks 50.
  - riscv64: used 6 676 KiB (2%), free 253 172, total 259 849, largest free 252 931, free blocks 28.

**Gate on unchanged code** (both verdicts from `target/suite-logs/`, head `91f8b7a8`, clean tree):

- `suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=91f8b7a8 seconds=140`. Proves the gate is green before any edit, so every later failure is attributable to a milestone.
- `suite.sh test cargo xtask test` → `PASS test exit=0 head=91f8b7a8 seconds=405`. Proves the unit and QEMU integration suites (x86_64) pass on the merged base — the plan's base moved from `1f6812f` to this merge (#245, #246, #248 landed on top), and behaviour is unchanged across all of it.

M0 changes no code; the commit carries this log entry only.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | session opened on a branch whose main-merge predated #245, so the plan's own reading list (plans/mmu-roadmap.md, docs/architecture/memory-models.md) did not exist until origin/main was merged in; resume.sh did not surface it | ENV-TRAP | ~10 min of git archaeology before the first edit
M0 | suite.sh check after the impl-log edit reported DIRTY-TREE; a docs-only milestone entry cannot pass a clean-tree verdict, so the clean-tree gate must run before the log edit | ENV-TRAP | one extra verdict line to explain
M0 | quiet-host.sh printed awk error "cannot use gawk builtin load as variable name" during the test-suite quiet check; harmless but noisy | ENV-TRAP | none, ignored
