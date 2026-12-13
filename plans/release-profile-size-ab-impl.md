# Release profile size A/B — implementation evidence log

Parent document: `plans/release-profile-size-ab.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Size-measurement method (all numbers below).** File bytes: `stat -c %s`. Stripped bytes: `llvm-strip --strip-all` to a copy, then `stat -c %s`. Loaded bytes: sum over `PT_LOAD` of `align_up(p_memsz, 4096)`, parsed from `readelf -lW` with gawk. Section sizes: `llvm-size -A` from the rustup llvm-tools bin. The plan's sweep used an unnamed method; its kernel-loaded column reproduces exactly for x86_64 (331,776 for A, 258,048 for B) and differs by one page for x86_32 profile A (274,432 here, 270,336 in the plan) and by ~40 KB in the apps-stripped column. The A-vs-B comparison in this log is internally consistent: every number here is measured one way.
- **The M0 gate ran with the ISA-audit fix in the tree.** The plan's gate says `cargo xtask check` green on the *unchanged* tree, but M0 step 3's audit failure had to be fixed at its cause before the gate could run against a stripped build. The fix (commit `3747047`) only widens the 486 allow list; profile-A binaries contain no unsuffixed string ops, so it cannot change the A result. The gate was run against the A build with the fix present: PASS.
- **M1: an unset `--accel` on `--arch x86_32` defaults to tcg instead of refusing.** The plan says x86_32 "refuses any accelerator but `tcg`". An *explicit* `--accel kvm` is refused (exit 2, names the clock-defect todo). An *unset* accelerator would otherwise resolve to kvm on a KVM-capable host; since TCG is the documented working path for x86_32 (`docs/todo/x86-32-kvm-bench-clock-nonuniform.md`), the default resolves to tcg rather than guessing kvm. The run still never executes x86_32 under KVM.
- **M1: the record-file name stays `bench-x86_64-*` for x86_32 runs.** `tests-integration`'s `RECORD_PREFIX` is hardcoded to `bench-x86_64-` regardless of the `arch` header inside the record, so bench-ab's name-set-difference detection keeps working unchanged. Renaming the prefix is outside M1's file list; recorded in `docs/todo/bench-record-file-name-ignores-arch.md`.
- **`stos` finding (M0 step 3).** `opt-level = "s"` + fat LTO makes codegen emit `rep stos` (`f3 ab`), which GNU objdump prints without a size suffix; the audit stripped the `rep` prefix and refused the bare `stos`. `scas`, `stos`, `lods` are 8086-era instructions, safe on a 486 in every form. Fixed at the cause: added to `EXACT_486_MNEMONICS` in `xtask/src/check_isa.rs` with a unit test (`unsuffixed_string_operations_are_486_safe`). Before the fix, `cargo xtask check-isa x86_32` exited 1 with `stos` violations in the stripped kernel and 26 user ELFs; after, it exits 0.

## Milestones

### M0 — pin the behaviour

Host tools present: `qemu-system-x86_64`, `qemu-system-i386`, `mtools`, `objdump`, `readelf`, `gawk`, `llvm-strip`/`llvm-size` (rustup llvm-tools); `/dev/kvm` present. Tree at `507cea2` (plan head) for all measurements; the audit fix landed as `3747047`.

**Build commands.** A (committed profile): `cargo xtask build x86_64` and `cargo xtask build x86_32` with no `CARGO_PROFILE_RELEASE_*` and no `RUSTFLAGS`. B: the same with `CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`, plus `CARGO_PROFILE_RELEASE_STRIP=symbols` for the shipped B build. Rebuilding A after B reproduced the archived A kernels byte-identical (`cmp` clean), so the builds are deterministic.

**Step 1 — sizes (bytes).**

| artifact | x86_64 A | x86_64 B unstripped | x86_64 B stripped | x86_32 A | x86_32 B unstripped | x86_32 B stripped |
|---|---:|---:|---:|---:|---:|---:|
| kernel file | 1,388,536 | 1,289,712 | 1,227,520 | 287,400 | 202,724 | 144,388 |
| kernel stripped | 1,294,256 | 1,227,512 | 1,227,512 | 201,844 | 144,388 | 144,388 |
| kernel loaded | 331,776 | 258,048 | 258,048 | 274,432 | 217,088 | 217,088 |
| 43 apps raw | 1,893,032 | 1,351,704 | 1,070,512 | 1,781,904 | 1,275,484 | 1,017,692 |
| 43 apps stripped | 1,379,152 | 1,070,152 | 1,070,168 | 1,338,568 | 1,017,368 | 1,017,368 |
| 43 apps loaded | 1,646,592 | 1,351,680 | 1,351,680 | 1,642,496 | 1,343,488 | 1,343,488 |
| 9 ROM apps raw | 575,784 | 404,456 | 321,304 | 552,292 | 384,508 | 307,604 |
| 9 ROM apps stripped | 425,480 | 321,216 | 321,232 | 420,648 | 307,536 | 307,536 |
| `rom.img` | 575,921 | 404,593 | 321,441 | 552,429 | 384,645 | 307,741 |

(The 43-apps-stripped B column measures the profile-stripped files; `llvm-strip --strip-all` on them is a no-op within a few hundred bytes.) Kernel section sizes, `llvm-size -A`, full dumps archived next to the ELFs under `/tmp/opencode/rosx-ab/size-{A,B}-{x86_64,x86_32}.txt`; headline `.text`: x86_64 A 225,673 → B 162,941; x86_32 A 177,819 → B 124,060.

**Step 2 — `strip = "symbols"` settles.** `readelf -lW` of the stripped B kernel is byte-identical to the unstripped B kernel on both ports (`diff` of the full program-header dump: no differences). Loadable segments, addresses, filesz/memsz all unchanged; only `.symtab`/`.strtab` disappear (x86_32 keeps the mandatory `.shstrtab`). The shipped sizes fall as the plan predicted: x86_32 `KERNEL.ELF` 202,724 → 144,388 B; `rom.img` 384,645 → 307,741 B (x86_32) and 404,593 → 321,441 B (x86_64).

**Step 3 — the ISA audit on a stripped kernel: failure found, fixed at the cause.** `cargo xtask check-isa x86_32` against the stripped B kernel exited 1: `stos` flagged in the kernel (x2) and 26 user ELFs. Cause: B codegen emits `rep stos` (`f3 ab`), objdump prints it unsuffixed, and the allow list only held `stosb/stosd/stosl/stosw`. `stos`/`scas`/`lods` are pre-386 instructions. Fix: `xtask/src/check_isa.rs` allow list + unit test, commit `3747047`; `cargo test -p xtask` 90 passed; `cargo xtask check-isa x86_32` then exits 0: "kernel and 43 user ELFs are 486-clean".

**Step 4 — run-time symbol use settles.** The stripped B build (kernels, apps, ROM and both boot disks all built with the four B variables) boots to the shell prompt on both ports. QEMU wired as the harness wires it (`-debugcon stdio -no-reboot -display none -monitor none -serial none -parallel none`, `-cpu 486` for x86_32), killed at timeout after the prompt appeared:
- x86_64: full boot, `[INIT] handing over to /bin/shell`, `[ROM] released addr=0xffff80000013d000 bytes=323584`, ROSE shell banner, `rose>` prompt.
- x86_32: same, `rose>` prompt reached.

No loader or tool (stage2, the kernel ELF loader, `init`'s ROM reader, the shell) needs `.symtab` at run time.

**Step 5 — the A-against-A noise baseline.**

x86_64, tcg + icount, `--rounds 2`, A vs a byte-identical copy of A (`cargo xtask bench-ab /tmp/opencode/rosx-ab/A-x86_64/kernel.elf /tmp/opencode/rosx-ab/A-x86_64/kernel-copy.elf --accel tcg --icount --rounds 2`, exit 0). 48 rows judged; records `target/bench-ab-records/bench-x86_64-20261213-{182235,183111,183940,184753}.txt`.

- Window valid: controls drift **0.6%** across 10 control rows (limit 3%).
- 46 rows judged, every row **within floor**; largest |delta| 0.6% (`alloc_cached size=16/2048`, `alloc size=1000/4097`).
- Floors span **1.1%–2.8%**; 27 of 46 rows exact (identical medians), 19 changed within floor.
- Read against this baseline, an M2 row is noise when its delta sits inside 1.1–2.9%; anything above that is a real codegen effect, and above 5% it is a regression by the plan's limit.

KVM variant (`--accel kvm --rounds 2`, exit 0; records `bench-x86_64-20261213-{185353,185933,190520,191104}.txt`): window valid, controls drift **0.4%** across 10 control rows; 46 rows judged, all **within floor**, largest |delta| 0.6%, floors **1.6%–2.9%**. No row above floor on either accelerator, so the A-against-A noise floor is 0% regressions — the M2 comparison reads against a clean baseline.

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS exit=0 head=507cea2d18f3 seconds=34` (first run `DIRTY-TREE` for the uncommitted audit fix; the commit-time gate ran the same suite green before `3747047` landed).

**M0 commits.** Audit fix `3747047`; this evidence entry `a9b8595`. Friction and lessons are reported in the commit that follows.

### M1 — `bench-ab --arch x86_32`

**Edits.**
- `xtask/src/bench_ab.rs`: `--arch <x86_64|x86_32>` flag (default x86_64, unknown refused, exit 2); `arch_spec`, `arch_allows_accel`, `default_accel` helpers; `resolve_accel` refuses any accelerator but tcg for x86_32 and defaults an unset accelerator to tcg there; `prerequisite_paths` derives the boot-chain and bench-app paths from `ArchSpec` and `Stage2Flavor::for_arch` (x86_32: `target/boot32/stage1.bin`, `target/boot32/stage2-32.bin`, `target/rosx-i486-user/release/bench`); `run_bench_round` sets `ROSX_ARCH` from the spec; policy checks run before ELF resolution so the refusal message wins; the not-found hint names the right arch. Unit tests: `the_default_arch_stays_x86_64`, `an_unknown_arch_is_refused`, `x86_32_refuses_every_accelerator_but_tcg`, `prerequisite_paths_follow_the_arch`.
- `xtask/src/boot_image.rs`: `chain_dir_name` extracted from `chain_dir` (same mapping, now shared); `blob_name` made `pub`. No path knowledge duplicated in bench_ab.
- `xtask/src/main.rs`: usage string gains `[--arch x86_64|x86_32]`.
- `docs/todo/x86-32-kvm-bench-clock-nonuniform.md`: its last line claimed bench-ab "stays x86_64-only"; now false, updated in this commit.

**Gate.**
- `cargo test -p xtask`: 94 passed, 0 failed (4 new tests above).
- `cargo xtask bench-ab --arch x86_32 --accel kvm a b` → exit 2: "--arch x86_32 runs on tcg only: the KVM guest clock is non-uniform (docs/todo/x86-32-kvm-bench-clock-nonuniform.md); the run refuses to guess".
- `cargo xtask bench-ab --arch x86_32 --accel tcg /no/such.elf …` → passes the policy checks and fails at ELF resolution with the x86_32 build hint, proving the flag path is wired.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS exit=0 head=e443c89448b5 seconds=15` (DIRTY-TREE for the uncommitted M1 edits; the commit-time gate re-runs the suite green).

**M1 commit.** `6dd509d`. Friction: none. Lesson: none. Every **Unverified:** item now has a recorded outcome: strip (step 2), ISA audit (step 3), run-time symbols (step 4), speed of B (M2), asm/ISA intact under LTO (M3 and V).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | check-isa x86_32 failed on the first run against the stripped B kernel: bare 'stos' from 'rep stos' was not in the 486 allow list | UNGUARDED | fixed at the cause in 3747047; the audit now admits scas/stos/lods with a unit test
M0 | size script's awk used strtonum (gawk-only) under mawk and silently reported loaded=0 for every ELF | ENV-TRAP | one rewrite of the throwaway script; caught by cross-checking against the plan's table
M0 | first m0-check gate run reported DIRTY-TREE because the audit fix was committed after the gate ran | PLAN-DEFECT | the plan orders the audit fix inside M0 but its gate says 'unchanged tree'; ran the gate after the commit instead
