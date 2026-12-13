# Release profile size A/B — implementation evidence log

Parent document: `plans/release-profile-size-ab.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Size-measurement method (all numbers below).** File bytes: `stat -c %s`. Stripped bytes: `llvm-strip --strip-all` to a copy, then `stat -c %s`. Loaded bytes: sum over `PT_LOAD` of `align_up(p_memsz, 4096)`, parsed from `readelf -lW` with gawk. Section sizes: `llvm-size -A` from the rustup llvm-tools bin. The plan's sweep used an unnamed method; its kernel-loaded column reproduces exactly for x86_64 (331,776 for A, 258,048 for B) and differs by one page for x86_32 profile A (274,432 here, 270,336 in the plan) and by ~40 KB in the apps-stripped column. The A-vs-B comparison in this log is internally consistent: every number here is measured one way.
- **The M0 gate ran with the ISA-audit fix in the tree.** The plan's gate says `cargo xtask check` green on the *unchanged* tree, but M0 step 3's audit failure had to be fixed at its cause before the gate could run against a stripped build. The fix (commit `3747047`) only widens the 486 allow list; profile-A binaries contain no unsuffixed string ops, so it cannot change the A result. The gate was run against the A build with the fix present: PASS.
- **M1: an unset `--accel` on `--arch x86_32` defaults to tcg instead of refusing.** The plan says x86_32 "refuses any accelerator but `tcg`". An *explicit* `--accel kvm` is refused (exit 2, names the clock-defect todo). An *unset* accelerator would otherwise resolve to kvm on a KVM-capable host; since TCG is the documented working path for x86_32 (`docs/todo/x86-32-kvm-bench-clock-nonuniform.md`), the default resolves to tcg rather than guessing kvm. The run still never executes x86_32 under KVM.
- **M2: an extra A/A control run on x86_32, beyond the plan's steps.** The user-side deltas were implausible enough to question the baselines, so one more record (A apps, A kernel, same command) proved the baselines reproducible within ±3% and the deltas attributable to the app build. Cost: one rebuild and one ~5 min run; it turned an unreportable anomaly into a finding.
- **M2: the x86_32 A/B runs without icount.** The plan's M2 step 3 command (`--accel tcg --icount`) exceeded the harness's 600 s sweep budget on the 486-class guest: kernel A's first boot completed only the `alloc` family in 601.35 s and the test panicked at `expect_output_since("=== Bench Finished ===", SWEEP_BUDGET)`. The plan's own Today section calls icount *optional* on x86_32 ("the working path is TCG, optionally with `ROSX_QEMU_ICOUNT=1`"), and `docs/todo/x86-32-kvm-bench-clock-nonuniform.md` proves plain TCG benches healthily there. The rerun is `--arch x86_32 --accel tcg --rounds 2`; the bench-ab control rows still validate the window, and the A/B delta compares like with like inside one run.
- **M1: the record-file name stays `bench-x86_64-*` for x86_32 runs.** `tests-integration`'s `RECORD_PREFIX` is hardcoded to `bench-x86_64-` regardless of the `arch` header inside the record, so bench-ab's name-set-difference detection keeps working unchanged. Renaming the prefix is outside M1's file list; recorded in `docs/todo/bench-record-file-name-ignores-arch.md`.
- **M3: saved-SP depth replaces `deep_watermark` as the measurement method.** The plan's M3 says to measure `deep_watermark` "the same way the original sizing did", but the x86_32 scan is provably blind (the top two stack words are never written by `seed_task_frame`, so depth reads 0 forever) and even x86_64's contiguous scan undercounts gaps (vfsd: 62 vs 4,499 words). M3 records `(stack.top() − saved SP) / word size` at every switch — exact, arch-independent, and it reproduces the original ~35 KiB sizing figure on x86_64. The blind-scan bug is pre-existing (present under A), not profile-B's doing, so this PR does not fix it; `docs/todo/x86-32-stack-watermark-blind.md` carries the trigger and the fix sketch.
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

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS exit=0 head=507cea2d18f3 seconds=34` (first run `DIRTY-TREE` for the uncommitted audit fix; the commit-time gate ran the same suite green before `3747047` landed). Every **Unverified:** item now has a recorded outcome: strip (step 2), ISA audit (step 3), run-time symbols (step 4), speed of B (M2), asm/ISA intact under LTO (M3 and V).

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

**M1 commit.** `6dd509d`. Friction: none. Lesson: none.

### M2 — run the A/B on both ports

**Step 1 — the kernels.** Built and archived during M0 (head `507cea2`, deterministic: the post-M0 A rebuild was byte-identical): `/tmp/opencode/rosx-ab/{A,B}-{x86_64,x86_32}/kernel.elf`; the B kernels are the profile-stripped shipped form. `target/` held the A apps and A boot chain for every kernel-side run below, so the apps stayed constant.

**Step 2 — x86_64.** `cargo xtask bench-ab --arch x86_64 --accel tcg --icount --rounds 2 <A> <B>` (exit 0; records `bench-x86_64-20261213-{192726,193534,194352,195210}.txt` — the run's four boots) and `--accel kvm --rounds 2` (exit 0; records `{195748,200331,200916,201506}.txt`). Both windows valid: control drift 0.9% (icount) and 1.5% (KVM), 10 control rows each.

icount verdict column (the determinism authority), 46 rows:

- 27 rows within floor, 19 above floor. Every above-floor `alloc` row sits in **2.2–3.2%** (B slower), consistently across sizes; large `alloc` (≥1 MiB) is 1.2–1.9% (within floor); `alloc_cached` small sizes are within ±1% (B slightly faster); `alloc_churn` exact.
- `yield shape=voluntary`: **712,347 → 648,871 ops/s, 8.9% slower**, floor 2.1%.
- `WARNING: threshold exceeded: yield shape=voluntary, x86_64, 8.9% (limit 5%)`

KVM verdict column (real timing), 46 rows: small `alloc` rows 2.0–3.8% **faster** under B; `alloc_cached` ≥ 256 KiB rows **6.3–7.2% slower** under B; `yield` +43.6% with a 21.1% floor (the row is noisy on real timing — icount puts it at 8.9%):

- `WARNING: threshold exceeded: alloc_cached size=262144 align=8, x86_64, 6.8% (limit 5%)`
- `WARNING: threshold exceeded: alloc_cached size=524288 align=8, x86_64, 6.8% (limit 5%)`
- `WARNING: threshold exceeded: alloc_cached size=1048576 align=8, x86_64, 6.3% (limit 5%)`
- `WARNING: threshold exceeded: alloc_cached size=2097152 align=8, x86_64, 6.8% (limit 5%)`
- `WARNING: threshold exceeded: alloc_cached size=4194304 align=8, x86_64, 7.2% (limit 5%)`
- `WARNING: threshold exceeded: yield shape=voluntary, x86_64, 43.6% (limit 5%)`

The icount run shows the large-`alloc_cached` KVM deltas are timing artifacts, not codegen: under the deterministic judge those rows are 0.9–1.8% (within floor). The yield regression is real on both judges.

**Step 3 — x86_32.** The plan's `--icount` command exceeded the harness's 600 s sweep budget on the 486 guest (kernel A completed only the `alloc` family in 601.35 s; see Decisions taken). Rerun: `cargo xtask bench-ab --arch x86_32 --accel tcg --rounds 2 <A> <B>` (exit 0; records `bench-x86_64-20261213-{203105,203504,203907,204313}.txt`). Window valid: control drift 2.6% across 10 control rows.

- `alloc` family: B slower by 1.1–4.6%, 10 rows above floor, all under the limit; the 486 guest shows the same shape as x86_64 icount.
- `alloc_cached` small sizes: B ~2% faster; mid sizes (16 KiB–131 KiB) B slower 3.6–5.0%; `alloc_cached size=4097`: **6.0% slower**, floor 2.4%.
- `yield shape=voluntary`: **298,840 → 218,492 ops/s, 26.9% slower**, floor 4.5% — the regression is larger on the 486 port and confirms the icount finding.
- `WARNING: threshold exceeded: alloc_cached size=4097 align=8, x86_32, 6.0% (limit 5%)`
- `WARNING: threshold exceeded: yield shape=voluntary, x86_32, 26.9% (limit 5%)`

**Step 4 — the user side.** Apps rebuilt with the four B variables (A kernel held via `ROSX_KERNEL_ELF`), one record per arch: x86_64 `--accel tcg --icount` (record `bench-x86_64-20261213-205306.txt`), x86_32 `--accel tcg` (record `...-205716.txt`); both exit 0. Baselines: x86_64 against the four M0 A/A icount records; x86_32 against the two A-side records of the M2 x86_32 run (M0 recorded no x86_32 baseline).

x86_32 deltas looked implausible at first (alloc rows 16–65% slower, small `alloc_cached` ~2× faster), so a **control run** settled attribution: A apps rebuilt, A kernel, same command (record `...-210948.txt`). The control reproduces the A/A baseline within **±3% on every row**, so run-to-run variance is small and the deltas belong to the app build, not the host. Calibration is not the confound either: at `alloc size=16` control and B-app both calibrated 122,880 iterations (970 ms vs 1,210 ms); at `alloc_cached size=16` the B app's per-op cost is 185 ns against the control's 356 ns.

Reported deltas (B apps vs A apps, kernel held at A; positive = B slower):

- x86_32: `alloc` family 16–65% slower (worst at 131072/262144: ~64%); `alloc_cached` ≥ 16 KiB 6–60% slower; `alloc_cached` ≤ 4 KiB **81–91% faster** (≈2× the cache-hit rate); `alloc_churn` 11% slower; `yield` unchanged (−1%).
- x86_64: most rows within ±4%; `alloc_cached` ≤ 4 KiB 10–21% faster; `alloc_churn` 7% faster; one outlier `alloc size=262144` 40% slower while its neighbours (131072, 524288) are within ±4% — heap-churn state sensitivity, single sample, no x86_64 control run.
- Reading: profile B makes the pure user-space cache-hit loop ~2× faster on x86_32 (fat LTO inlines across the module boundaries o2 pays call overhead on) and makes the syscall-heavy alloc loop slower; the plan judges the kernel side, where apps were held constant, so these numbers are reported, not judged, and carry no WARNING verdict.

**Step 5 — values, heads and deltas.** All M2 records carry `git_commit=8e071e6`; the kernel ELFs were built from the `507cea2` tree state (no kernel source changed between `507cea2` and `8e071e6`; the M0 rebuild proved byte-identity). Percent differences against the A/A baselines are the `delta%` columns above and in the logs `/tmp/opencode/rosx-ab/m2-{x86_64-tcg-icount,x86_64-kvm,x86_32-tcg}.log`. The WARNING lines for every row over 5% are in steps 2 and 3 above: `yield shape=voluntary` on both ports (8.9% icount x86_64, 26.9% x86_32) and `alloc_cached size=4097` on x86_32 (6.0%), plus the five large-`alloc_cached` KVM rows (6.3–7.2%) that the icount run shows to be timing artifacts.

**Gate.** Records exist under `target/bench-ab-records` (12 kernel-side + 3 user-side/control). No control window is invalid: drifts were 0.9%, 1.5% and 2.6% against the 3% limit. Every kernel-side row over 5% carries its WARNING line above.

**M2 commit.** `fab7815`. Friction: two PLAN-DEFECT events (the icount budget overrun and the missing x86_32 A/A baseline), logged below. Lesson: none proposed — both wrinkles are plan-internal and were resolved inside the milestone; a plan-writing rule change would need approval.

### M3 — stack depth, layout and the ISA audit on B

**Step 1 — the watermark, measured on B, both ports.** The plan says to measure `deep_watermark` "the same way the original sizing did". That method turned out to be unusable on x86_32 and demonstrably lossy on x86_64, so M3 records **saved-SP depth** instead — `(stack.top() − task.stack_pointer) / sizeof(usize)` printed at every switch observation in an instrumented throwaway build (instrumentation reverted before commit; the probe test deleted). Saved SP is the exact suspended depth, and it matches the original sizing: x86_64's 4,499 words × 8 B ≈ 35 KiB is the figure the docs have always quoted for the format chain.

Method: instrumented B builds (`opt-level=s`, fat LTO, cgpu=1, **strip unset** so symbols survive for verification), archived at `/tmp/opencode/rosx-ab/B-instr2-{x86_64,x86_32}/kernel.elf`; probe = boot the stamped master disk, run the plan's chain (`mkdir /hdd` → `attach ATA` → `format ata0d1` → `mount ata0d1 /hdd` → `ls`), take per-task maxima; logs `/tmp/opencode/rosx-ab/m3-probe3-{x86_64,x86_32}.log` (both runs exit 0). Attribution: the peak occurs at the **mount of the newly formatted volume**, after `format ok` (x86_32: max-before-format 7,067 → peak 9,251 at the mount step); maxima are stable — each peak value appears twice, rising then plateauing.

Peak depths in words (B profile; budget = `STACK_WORDS`):

| task | x86_64 (budget 8192) | margin | x86_32 (budget 12288) | margin |
|---|---|---|---|---|
| vfsd | 4499 (35,992 B) | 3693 (45.1%) | 9251 (37,004 B) | 3037 (24.7%) |
| blockd | 1306 | 6886 | 2437 | 9851 |
| init | 1260 | 6932 | 2367 | 9921 |
| shell | 793 | 7399 | 1403 | 10885 |
| attach | 697 | 7495 | 1281 | 11007 |
| atad | 203 | 7989 | 301 | 11987 |
| mount | 155 | 8037 | 219 | 12069 |
| mkdir | 153 | 8039 | 213 | 12075 |
| format | 151 | 8041 | 213 | 12075 |

Byte depths are nearly equal across ports (35,992 vs 37,004) — the stack is dominated by fixed-size buffers, confirming the doc claim. Deepest task is `vfsd` on both; every task is below `STACK_WORDS` with the margins written above. **Gate condition satisfied.**

**Why not `deep_watermark`: a pre-existing bug on x86_32.** With the instrumented build, x86_32 printed zero depth lines while running: `observe_depth` scans down from `words()[STACK_WORDS − 1]`, which on x86_32 is never written — `seed_task_frame` (`arch/x86_32/src/cpu.rs`) lowers `top` by 8 for ABI alignment and its first write lands at `words()[STACK_WORDS − 3]`, so the top two words keep the `0xDEAD_BEEF` fill forever and the scan always stops at depth 0. Proof: with `init` running 4,632 bytes deep, the debug build printed `top1=deadbeef top2=deadbeef depth=0` (`/tmp/opencode/rosx-ab/m3-dbg2-boot-x86_32.log`). x86_64's `initialize_stack` writes `words()[STACK_WORDS − 1]`, so its scan works, but it is gap-sensitive: vfsd shows 62 contiguous words there vs 4,499 saved-SP words. Consequence: the `is_exhausted` tripwire never fires on x86_32 (only the `SpillIntoGuard` saved-SP check remains). This is unrelated to profile B — it is in the seeding layout, present under A too — so it is NOT fixed here (a kernel behaviour change needing its own evidence); recorded in `docs/todo/x86-32-stack-watermark-blind.md` and reported to the maintainer.

x86_64 `deep_watermark` maxima, for the record (contiguous-scan undercounts, see above): attach 570, shell 524, mkdir 246, mount 226, format 222, atad 114, vfsd 62.

**Step 2 — sizes.** Same method as M0 (Decisions taken), rebuilt clean with `CARGO_PROFILE_RELEASE_STRIP=symbols` after reverting the instrumentation; builds deterministic (M0 `cmp` check). Section-level attribution is in the M0 size files; the M3 rebuild reproduces them byte-for-byte (same source as `fab7815` plus nothing).

**Step 3 — the audit and the gate on B.** `cargo xtask check-isa x86_32` against the B binaries: `kernel and 43 user ELFs are 486-clean`. Full gate on B (four `CARGO_PROFILE_RELEASE_*` env vars set): suite `m3-check`, **PASS exit=0 head=0b408f92a4e9 seconds=16**, log `target/suite-logs/m3-check.log`.

**Gate.** Watermark below `STACK_WORDS` on both ports with the margins written down (table above); `cargo xtask check` green on B.

**M3 commit.** `d70e919`. Deviation recorded: saved-SP measurement instead of `deep_watermark`, per the x86_32 finding above.

### M4 — adopt profile B

**The stop-and-ask fired, and the maintainer overrode it.** The plan's M4 says: adopt only if M2 shows no hot-path row over the limit, otherwise stop and ask. M2 did (yield voluntary 8.9% x86_64 icount / 26.9% x86_32; `alloc_cached size=4097` 6.0% x86_32), so the executor asked; the maintainer chose **adopt B anyway** — footprint over the regressed rows. The override and every accepted number are recorded in `docs/decisions/release-profile-adopts-size-over-speed.md`.

**Change.** `Cargo.toml` `[profile.release]`: `opt-level = 2` replaced by `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`. No other file changes code; the decision record is the only new document (the plan's template anticipated rejected `z`/thin-LTO measurements — none exist, and the record says so instead of citing the 2026-10-27 investigation's partial `z` data as if measured).

**Gate.** With the committed profile and no `CARGO_PROFILE_RELEASE_*` overrides, `cargo xtask build x86_64` and `cargo xtask build x86_32` reproduce the M3 sizes exactly: kernel files 1,227,520 / 144,388 B, loaded 258,048 / 217,088 B — and both kernels are **byte-identical** to the archived M0 B builds (`cmp` clean on both ports), confirming the committed profile is the measured one. `cargo xtask check` green on the final tree: the commit-time gate (suite below).

**M4 commit.** `799fac5`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

`bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet v-merge cargo xtask verify` → **`PASS v-merge exit=0 head=799fac5c3865 seconds=325`**, log `target/suite-logs/v-merge.log` (5,995 lines): 26 `PASS`, 0 `FAIL`, ending `==> verify: gate, build, integration on every arch, and boot-test all green`. The verdict belongs to head `799fac5` (the M4 adoption); the only later push is `9d65c2b`, a docs-only impl-log SHA line — the `STALE-HEAD`/`DIRTY-TREE` stamps on the verdict line are that edit landing mid-run, not a code change.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | check-isa x86_32 failed on the first run against the stripped B kernel: bare 'stos' from 'rep stos' was not in the 486 allow list | UNGUARDED | fixed at the cause in 3747047; the audit now admits scas/stos/lods with a unit test
M0 | size script's awk used strtonum (gawk-only) under mawk and silently reported loaded=0 for every ELF | ENV-TRAP | one rewrite of the throwaway script; caught by cross-checking against the plan's table
M0 | first m0-check gate run reported DIRTY-TREE because the audit fix was committed after the gate ran | PLAN-DEFECT | the plan orders the audit fix inside M0 but its gate says 'unchanged tree'; ran the gate after the commit instead
M2 | the plan's x86_32 command (--accel tcg --icount) cannot finish: the 486 guest needs more than the harness's 600 s sweep budget, so kernel A's first boot failed; the plan's own Today section calls icount optional on x86_32 | PLAN-DEFECT | one failed ~10 min run; rerun without icount per the plan's own workaround
M2 | the plan tells M2 step 4 to compare against 'the A/A record from M0', but M0 recorded no x86_32 baseline; the M2 run's own A-side records served as the baseline | PLAN-DEFECT | none once noticed; the A-side records are equivalent
M3 | the plan's M3 measurement method (deep_watermark 'the same way the original sizing did') is unusable on x86_32: the contiguous scan is blind there (seed frame never writes the top words) and gap-sensitive on x86_64; discovered after hours spent cross-checking stripped binaries whose strings are referenced GOT-relative, so address scans found nothing | PLAN-DEFECT | ~2 h of disassembly dead-ends plus one instrumented-rebuild cycle; settled by a runtime print, method deviation recorded in Decisions taken
M3 | x86_32 deep-watermark tripwire is dead (pre-existing, unrelated to B): is_exhausted can never fire, only SpillIntoGuard protects | UNGUARDED | not fixed here (kernel behaviour change); docs/todo/x86-32-stack-watermark-blind.md carries the trigger and fix sketch
