# PSX CD-ROM DMA — implementation evidence log

Parent document: `plans/psx-cdrom-dma.md`. Base: `main@b5c18168` (#259 merge commit `b5c18168447d48c3c631cf2a887c21a81d2a954e`; the draft was written against `main@d37bf19`). Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **M0 base:** PR #259 is merged at `b5c18168447d48c3c631cf2a887c21a81d2a954e`; that is the new base. The current measurement head is `af82f27f439c`, which contains the merged mainline and the plan-only commits.
- **Reference implementations read before M0:** psyqo `93e03949615287fdd3298b42eb06d60e4caafab9` (`cdrom-device-readsectors.cpp`, `kernel.cpp`) and PSn00bSDK `5d9aa2d3dfc7d6e51c2eb942ab4cdbae5571a40a` (`misc.c`, `common.c`, `cdread.c`). Both use channel 3 with `MADR`, `BCR = words | 1 << 16`, `CHCR = 0x11000000`, and a busy-bit poll; psyqo enables the channel through `DPCR`.
- **Design-review invariants:** keep `cdd` behind `CdPorts`; the kernel owns `DPCR`, and channel 3 is granted to user space only through `IO_POOL`. M0 changes no `system`, `protocol/*`, scheduler, kernel, 486 floor, dependency, ABI, or wire format. Every PSX behaviour claim is an emulator claim, not hardware evidence.
- **M0 characterization:** the existing fake-drive tests already cover a foreign header causing a new seek and the retry cap. I strengthened them with explicit `SETLOC`/`PAUSE` counts and an initial-plus-`MAX_RETRIES` `READN` count instead of adding duplicate tests; the production driver is unchanged.
- **Benchmark method:** the largest disc file is `/srv/vfsd` (334236 bytes). Guest time is the difference between the `mem` uptime samples immediately before and after `wc --checksum /srv/vfsd`; the existing `mem` report has one-second resolution. The baseline is tied to head `af82f27f439c`, not to a later tree.
- **M0 commit:** `f910ea50` is recorded here in M1, as required by the next-commit rule.
- **M1 unsafe:** `arch/mips/psx/src/main.rs:81` — one volatile `DPCR` read and bit-15 write at boot to enable channel 3 while preserving every other field. Kernel-owned MMIO has no safe Rust register API; the wrapper's doc comment links `docs/rationale/mips-psx-machine-seams.md`, and the baseline raise and decision record land in this commit.
- **M1 invariants:** the kernel alone writes `DPCR`; channel 3 is available to `cdd` only through the `IO_POOL` grant. Enable happens after SIO initialization and before any user task starts, with no scheduler, `system`, `protocol/*`, ABI, wire, dependency, or 486-floor change.
- **Temporary spike unsafe (not committed):** `arch/mips/psx/src/main.rs:88` — one volatile `DPCR` read and bit-15 write just after SIO initialization to enable channel 3 for the spike. The spike and this token are reverted before the M0 gate and commit; the permanent M1 unsafe is recorded separately above.
- **M2 invariants:** `cdd` remains behind `CdPorts`; the kernel alone owns `DPCR`, and `cdd` uses only its granted channel-3 window. The aligned `SectorBuffer` is owned by `CdDrive`, `dma_sector` is the only sector-transfer route, and `BFRD` is disarmed after a completed or failed transfer. No `system`, `protocol/*`, ABI, wire, scheduler, dependency, or 486-floor change is made; `cdd` adds no `unsafe` token.
- **M2 commit and M3 method:** M2 is commit `90b87169778b`. The M3 idle runs use the same largest-file/uptime method as M0, with an exact checksum assertion added in the temporary harness. For the primary load comparison, the original M0 harness was restored so the harness does not change between the two heads; one additional stricter-harness trial is recorded separately. The harness is untracked and removed before the gate.
- **M3 load follow-up:** all five primary M3 trials had zero failed reads and zero wrong checksums. This is a proposal to close `docs/todo/psx-disc-reads-fail-under-cpu-load.md` for the maintainer, not a unilateral closure or a hardware claim; the todo remains open pending that decision.
- **M3 commit and M4 invariants:** M3 is commit `e2ff02e15c39`. M4 keeps the existing DMA ownership and polling boundaries, changes only the drive-speed mode after the required A/B, and removes every temporary re-seek print and measurement harness before the gate. Double speed is an emulator decision in `docs/decisions/psx-cdd-drive-speed.md`; no bus-timing, scheduler, retry, wire, dependency, or hardware claim is added.
- **Main reconciliation:** merge `origin/main@c2162a0d` without changing the M0–M4 implementation or recorded measurements. The shared decision record keeps both independent baseline raises (`arch/mips/psx` 29 → 30 for DPCR and `usrlib` 73 → 74 for the mutex guard), and the style baseline keeps both counts. This reconciliation adds no unsafe token, dependency, scheduler/retry/bus-timing change, or hardware claim; it adds no `system`/`protocol/*` ABI or wire change beyond the incoming mainline commits. `CdPorts`, kernel-owned `DPCR`, the `IO_POOL` grant, polled DMA completion, and exact checksum acceptance remain unchanged.
- **Review 6583688405 trial-count deviation:** the general load-limit section asks for at least five trials, while M4 step 3 specifically asks for at least three runs per timed case. The M4 single/double A/B used three runs per speed as M4 step 3 states; the separate M3 primary load comparison used five original-harness trials on each head. No additional M4 trials were run, and the recorded values remain unchanged.

## Milestones

### M0 — pin the behaviour

- **Characterization:** the existing fake-drive tests were strengthened with explicit re-seek/pause and retry-count assertions. `cargo test -p cdd -- --test-threads=1` passed 27/27 before the temporary spike; the restored tree will be rerun for the final gate.
- **No-load checksum:** `bash .claude/skills/xtask-verify/scripts/suite.sh m0-content-1 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow the_psx_disc_files_match_the_host_bytes -- --test-threads=1 --nocapture` → `PASS m0-content-1 exit=0 head=af82f27f439c seconds=127`. This proves the unchanged driver reads every disc file with the expected byte counts and checksums without load.
- **Guest-time baseline:** on head `af82f27f439c`, the largest file is `/srv/vfsd` (334236 bytes). `m0-guest-time-baseline-5` passed with `exit=0 seconds=19` (temporary harness, `DIRTY-TREE`); the valid transcript reports `334236 21ef372f /srv/vfsd`, `mem` uptime 5 s before and 16 s after, so the baseline is **11 s** at the existing one-second `mem` resolution.
- **Spike:** the temporary PIO/DMA implementation built with `cargo xtask build psx`. `m0-spike` passed (`exit=0 head=af82f27f439c seconds=11`), and the diagnostic `m0-spike-transcript-3` passed (`exit=0 seconds=6`). Its real guest transcript records `DPCR before 0x0`, `equal=true`, PIO address `0x80290374`, DMA address `0x80290c98`, and identical leading sector bytes; the comparison covered all 2340 bytes. Both addresses are KSEG0. The spike was then reverted, the unchanged image rebuilt, and `new-unsafe.sh --block main` reported zero added tokens.
- **Load measurement:** five valid unchanged-driver trials on head `af82f27f439c` used `spinner busy &` and read every disc file with `wc --checksum`. `m0-load-1`, `m0-load-2b`, `m0-load-3c`, `m0-load-4`, and `m0-load-5` reported `failed_reads=30`, `18`, `27`, `24`, and `38`, respectively; every trial reported `wrong_checksums=0` and `spinner_launched=true`. No wrong checksum was observed. The invalid `m0-load-2` and host-contention attempts are in the friction log, not counted as trials.
- **Final gate:** the restored-tree `cargo test -p cdd -- --test-threads=1` passed 27/27. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-1 cargo xtask check` → `PASS m0-check-1 exit=0 head=af82f27f439c seconds=161 DIRTY-TREE`. A fresh `cargo xtask build psx` then stripped all 55 user ELFs. The full command `bash .claude/skills/xtask-verify/scripts/suite.sh m0-psx-suite-1 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS m0-psx-suite-1 exit=0 head=af82f27f439c seconds=902 DIRTY-TREE`; every official PSX integration target passed on the unchanged driver. `DIRTY-TREE` reflects the M0 edits awaiting commit, not a skipped gate.
- **Benchmark bookkeeping:** the valid baseline is 11 s on head `af82f27f439c`; its difference against itself is 0.0%. No M2 comparison tree exists yet. The five load counts and their common head are recorded above.

**M0 checklist answers:**

1. **Documents:** the plan and evidence log now name the #259 merge base. The temporary spike and its diagnostics were reverted; no architecture claim was left false. `docs-for.sh` lists `disk-and-blockd.md`, whose existing contract remains unchanged in M0.
2. **Layers:** no production layer or dependency changed. `cdd` remains behind `CdPorts`; only its fake-drive tests were strengthened.
3. **Routing and release:** M0 adds no resource route or grant. The temporary DMA window and channel enable were removed, and the restored tree passed the full PSX suite.
4. **Cost:** the added assertions inspect a fixed command sequence; they add no guest runtime cost. The measurements use the existing `mem` and `wc` paths, with the one-second `mem` resolution stated above.
5. **Contracts:** no `system`, `protocol/*`, ABI, wire format, third-party dependency, scheduler, or 486-floor change was made.
6. **Numbers:** the baseline is 11 s at head `af82f27f439c`; `DPCR` before the spike was `0x0`; the five load counts are recorded. No memory pin or roster count changed.
7. **x86_32:** no x86_32 runtime code changed. The gate's x86_32 ISA stage passed; all runtime evidence in this milestone is PSX-emulator evidence, not hardware evidence.

**Not run at M0:** x86 and other-architecture integration suites and real-hardware validation. The full PSX integration suite and `cargo xtask check` passed as named above.

### M1 — enable and grant the channel

- **Edits:** `arch/mips/psx/src/virt.rs` now names `DPCR` (`0x1f80_10f0`) and the channel 3 block (`0x1f80_10b0`, len `0x0c`). `arch/mips/psx/src/main.rs` adds the pool entry and a small `enable_cd_dma` wrapper that reads `DPCR`, sets bit 15, and writes the other fields back unchanged after SIO initialization and before user tasks start. `docs/architecture/psx.md` records kernel ownership of `DPCR` and user programming through the grant; `docs/rationale/mips-psx-machine-seams.md` records the volatile-access invariant and the M0 spike evidence.
- **Unsafe record:** `new-unsafe.sh --block main` reported `arch/mips/psx/src/main.rs:81`; the reason is recorded under **Decisions taken**, and `new-unsafe.sh --check plans/psx-cdrom-dma-impl.md main` passed. The first `cargo xtask check-style` correctly failed with `arch/mips/psx has 30, baseline allows 29`. `cargo xtask check-style --update-baseline --allow-increase "Enable PSX CD-ROM DMA channel 3 at boot with one volatile DPCR read/write; the kernel owns DPCR and cdd uses only the granted channel window."` raised the count to 30 and wrote `docs/decisions/gate-baseline-unsafe-raised-2026-12-31.md`; the following `cargo xtask check-style` passed.
- **Gate:** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-1 cargo xtask check` → `PASS m1-check-1 exit=0 head=f910ea5056ab seconds=46 DIRTY-TREE`. A fresh `cargo xtask build psx` stripped all 55 user ELFs. The full command `bash .claude/skills/xtask-verify/scripts/suite.sh m1-psx-suite-1 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS m1-psx-suite-1 exit=0 head=f910ea5056ab seconds=906 DIRTY-TREE`; the unchanged PSX integration suite passed with the channel enabled and the new grant present.

**M1 checklist answers:**

1. **Documents:** the PSX invariant and the machine-seam rationale changed in the same commit as the code; the generated unsafe decision record is included.
2. **Layers:** the arch crate owns the hardware register operation; no kernel, user-space, or lower-layer concrete type was added. `cdd` remains unchanged until M2.
3. **Routing and release:** the existing `IoAcquire` pool admits the new range; there is no new user release route. `DPCR` has no user grant or release path.
4. **Cost:** one volatile read and one volatile write occur once at boot. The pool gains one entry; admission and release costs are otherwise unchanged, and there is no per-sector DMA cost in M1.
5. **Contracts:** no `system`, `protocol/*`, ABI, wire format, third-party dependency, scheduler, or 486-floor change was made.
6. **Numbers:** the unsafe baseline is 29 → 30 with its decision record; the register addresses are the plan's values. No memory pin or roster count changed.
7. **x86_32:** no x86_32 runtime code changed; the gate's x86_32 ISA stage passed. The M1 runtime evidence is PSX-emulator evidence only.

**Not run at M1:** the M2 user-space DMA transfer and real-hardware validation. The full PSX integration suite and `cargo xtask check` passed as named above.

### M2 — `cdd` reads with DMA

- **Edits:** `apps/cdd/src/lib.rs` replaces byte reads with an aligned boxed `SectorBuffer` and one `CdPorts::dma_sector` call per sector; the post-copy status/cause check is removed, while the header check and retry behavior remain. `apps/cdd/src/main.rs` acquires the second MMIO window, programs `MADR`, `BCR = 585 | 1 << 16`, and `CHCR = 0x11000000`, polls CHCR bit 24 with a bounded loop, and disables CHCR on a bound. Compiler fences surround the transfer. The fake drive now models whole-sector DMA, replacement before transfer, a successor pending after transfer, and DMA failure; the three required behavior tests are present.
- **Unit:** `cargo test -p cdd -- --test-threads=1` → 27 passed, 0 failed. The first converted run did not compile because the old byte-read fake remained; that acceptance failure is recorded in the friction log and was fixed at the test double, not by skipping tests.
- **Gate:** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-1 cargo xtask check` → `PASS m2-check-1 exit=0 head=66f058ab461e seconds=44 DIRTY-TREE`; the final exact-tree run `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-final cargo xtask check` → `PASS m2-check-final exit=0 head=66f058ab461e seconds=45 DIRTY-TREE`. A fresh `cargo xtask build psx` then stripped all 55 user ELFs.
- **Integration:** `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m2-psx-suite-3 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS m2-psx-suite-3 exit=0 head=66f058ab461e seconds=832 DIRTY-TREE`; every official PSX integration target passed with the DMA driver, including the disc checksum case. The first two attempts returned exit 4 without running because external `xtask verify` processes were live; both are in the friction log.

**M2 checklist answers:**

1. **Documents:** `disk-and-blockd.md` now describes the whole-sector DMA read and header check; `psx-cdrom-root.md` points its old PIO row to this plan. The PSX ownership invariant from M1 remains unchanged.
2. **Layers:** `CdDrive` names only `CdPorts`; `RegisterPorts` is the production adapter in the binary, and the fake remains test-only. No dependency arrow changed.
3. **Routing and release:** the existing `IoWindow` grant/drop path owns both windows. The DMA window has no additional release route; a failed acquisition exits as the CD window does, and `BFRD` is disarmed after transfer success or failure.
4. **Cost:** each sector now has three channel-register writes and a bounded poll instead of 2340 byte reads and bank writes. The poll bound is 300000 reads; M3 will measure the guest-time effect rather than claiming a speedup here.
5. **Contracts:** no `system`, `protocol/*`, ABI, wire format, third-party dependency, scheduler, or 486-floor change was made.
6. **Numbers:** the M0 baseline remains 11 s at `af82f27f439c`; no M2 timing result is claimed yet. The unsafe baseline remains 30 from M1, and this milestone adds no `unsafe` token.
7. **x86_32:** no x86_32 runtime code changed; the gate's x86_32 ISA stage passed. All M2 runtime evidence is PSX-emulator evidence only.

**Not run at M2:** the M3 before/after measurements and real-hardware validation. The full PSX integration suite and `cargo xtask check` passed as named above.

### M3 — measure

- **Heads and timing values:** the M0 baseline is **11 s** on `af82f27f439c` for `/srv/vfsd` (334236 bytes), using the one-second `mem` uptime resolution. The M2/M3 head is `90b87169778b`. Three valid idle trials on that head — `m3-time-2`, `m3-time-3b`, and `m3-time-4` — each measured **10 s**, with the exact expected byte count and checksum `21ef372f`; their spread is 0 s at this resolution. The observed difference is `(10 − 11) / 11 = −9.09%` (9.09% faster in these emulator trials), not a hardware timing claim. WARNING: threshold exceeded: /srv/vfsd idle read, psx, -9.09% (limit 5%). `m3-time-1` and `m3-time-3` did not run because the host filesystem filled while writing harness output; they are not measurements and are in the friction log.
- **Load values:** on M0 head `af82f27f439c`, the five valid original-harness trials `m0-load-1`, `m0-load-2b`, `m0-load-3c`, `m0-load-4`, and `m0-load-5` reported failed-read counts **30, 18, 27, 24, 38** (mean 27.4; range 18–38), with `wrong_checksums=0`. On M3 head `90b87169778b`, the five like-for-like original-harness trials `m3-load-original-1` through `m3-load-original-5` each reported **failed_reads=0, wrong_checksums=0, spinner_launched=true**. The observed failed-read mean difference is **−100%** in this five-trial set; wrong checksums stayed at zero. WARNING: threshold exceeded: failed-read mean under spinner busy, psx, -100% (limit 5%). The additional stricter-harness trial `m3-load-1` also reported `failed_reads=0`, `wrong_checksums=0`, and `spinner_launched=true`. No wrong checksum was observed, so no measurement was stopped by that rule.
- **Interpretation and follow-up:** DMA removed the observed load-related read failures in these PSX-emulator measurements, but this does not prove correct reads on real hardware or under every scheduling condition. With five trials showing no failure, I propose that the maintainer close `docs/todo/psx-disc-reads-fail-under-cpu-load.md`; it remains open here. No scheduler, retry-limit, bus-timing, or wire change was made.
- **Gate:** after deleting the temporary harness, `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check-1 cargo xtask check` → `PASS m3-check-1 exit=0 head=90b87169778b seconds=83 DIRTY-TREE`. The M2 full PSX suite remains the runtime gate for the same production head `90b87169778b` (`m2-psx-suite-3`, PASS, 832 s).

**M3 checklist answers:**

1. **Documents:** the evidence log records both heads, all timing/load values, the harness choice, and the open todo proposal. The production architecture documents from M2 remain accurate; no hardware claim is added.
2. **Layers:** M3 changes no production type or dependency; it only measures the existing `cdd` path and temporary test harness.
3. **Routing and release:** no resource route or release path changed. The temporary spinner and harness sessions are torn down by the existing harness.
4. **Cost:** the measurements use the existing `mem`, `wc`, and `spinner busy` paths. The timing resolution is one guest second; the load counts are observed outcomes, not a performance guarantee.
5. **Contracts:** no `system`, `protocol/*`, ABI, wire format, third-party dependency, scheduler, or 486-floor change was made.
6. **Numbers:** both SHAs and all values are recorded above; the timing difference is −9.09%, and the observed load mean difference is −100%. No memory pin or roster count changed.
7. **x86_32:** no x86_32 runtime code changed. The gate's x86_32 ISA stage applies; all runtime measurements are PSX-emulator evidence only.

**Not run at M3:** real-hardware validation and the final V suite. The M3 `cargo xtask check` gate passed as named above.

### M4 — measure double speed

- **Eligibility:** with the temporary mode bit set to `0xA0`, the unmodified disc checksum acceptance `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m4-double-content-1 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow the_psx_disc_files_match_the_host_bytes -- --test-threads=1 --nocapture` → `PASS m4-double-content-1 exit=0 head=e2ff02e15c39 seconds=79 DIRTY-TREE`. Thus the earlier #259 panic did not recur with DMA; no timing was done before this content gate.
- **Same-base A/B:** all A/B runs used base head `e2ff02e15c39` with the temporary mode and re-seek prints uncommitted (`DIRTY-TREE`). Single speed (`m4-single-time-1` through `-3`) measured **10 s, 10 s, 10 s**, each with `re_seeks=0` and the exact `/srv/vfsd` checksum. Double speed (`m4-double-time-1` through `-3`) measured **8 s, 8 s, 8 s**, each with `re_seeks=0` and the exact checksum. The idle difference is **−20%** at one-second resolution, outside the zero spread within either mode. WARNING: threshold exceeded: /srv/vfsd idle read, psx, -20% (limit 5%).
- **Load A/B:** single speed (`m4-single-load-1` through `-3`) each reported `failed_reads=0`, `wrong_checksums=0`, `spinner_launched=true`, `re_seeks=21`. Double speed (`m4-double-load-1` through `-3`) each reported `failed_reads=0`, `wrong_checksums=0`, `spinner_launched=true`, `re_seeks=12`. Double speed has no more failed reads and fewer observed re-seeks (21 → 12, **−42.86%**); the keep criterion is met. WARNING: threshold exceeded: re-seek count under spinner busy, psx, -42.86% (limit 5%). These are PSX-emulator measurements, not hardware evidence.
- **Decision and edits:** keep double speed through `SETMODE_DOUBLE_924 = SETMODE_SINGLE_924 | 0x80` (`0xA0`) in `apps/cdd/src/lib.rs`, used by `apps/cdd/src/main.rs`. Added a unit assertion for the mode bits, updated `docs/architecture/psx.md` and the old single-speed row in `plans/psx-cdrom-root.md`, and wrote `docs/decisions/psx-cdd-drive-speed.md`. Removed both temporary re-seek prints and the temporary harness; the production tree is single-source and contains no diagnostic measurement surface.
- **Unit:** `cargo test -p cdd -- --test-threads=1` → **28 passed, 0 failed** after cleanup.
- **Gate:** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check-1 cargo xtask check` → `PASS m4-check-1 exit=0 head=e2ff02e15c39 seconds=48 DIRTY-TREE`. A fresh `cargo xtask build psx` stripped all 55 user ELFs. The full cleaned-tree command `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m4-psx-suite-2 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS m4-psx-suite-2 exit=0 head=e2ff02e15c39 seconds=772 DIRTY-TREE`, including the disc checksum test. The first suite attempt, `m4-psx-suite-1`, failed before running tests when the full host filesystem caused `rust-lld` to receive `SIGBUS`; it is recorded in the friction log and is not a driver verdict. The A/B values above are experimental-tree evidence and are not represented as final-head timing evidence.

**M4 checklist answers:**

1. **Documents:** the drive-speed decision, PSX architecture note, old plan row, and this log agree on double speed and its emulator-only scope. Temporary diagnostics are absent from production.
2. **Layers:** the mode constant remains in `cdd`; no lower-layer type or dependency was introduced. `CdPorts` and DMA ownership are unchanged.
3. **Routing and release:** no resource route or release path changed. The temporary harness sessions and spinner were torn down; no diagnostic print remains in `cdd`.
4. **Cost:** double speed changes only the SETMODE parameter. The A/B records the observed idle and load effects and re-seek counts; no bus-timing or scheduler cost is hidden.
5. **Contracts:** no `system`, `protocol/*`, ABI, wire format, third-party dependency, scheduler, retry-limit, or 486-floor change was made.
6. **Numbers:** both A/B modes, all three-run values, re-seek counts, the base SHA, and the dirty experimental-tree status are recorded above. Final-head timing is not claimed.
7. **x86_32:** no x86_32 runtime code changed; the gate's x86_32 ISA stage applies. All M4 runtime evidence is PSX-emulator evidence only.

**Not run at M4:** final V on the committed head and real-hardware validation. The cleaned-tree gate and full PSX suite passed as named above.

## V — merge evidence

PASS final-verify-3 exit=0 head=845bc68a8157 seconds=2702 DIRTY-TREE
PASS final-psx-suite exit=0 head=845bc68a8157 seconds=767 DIRTY-TREE

- **Full verification:** `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 final-verify-3 cargo xtask verify` → `PASS final-verify-3 exit=0 head=845bc68a8157 seconds=2702 DIRTY-TREE`. The log ends with `==> verify: gate, build, integration on every arch, and boot-test all green`, `exit=0`, and `boot-test: 26 checkpoints, 0 failures, 0 skipped`.
- **Standalone PSX:** after a fresh `cargo xtask build psx` stripped all 55 user ELFs, `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 final-psx-suite env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS final-psx-suite exit=0 head=845bc68a8157 seconds=767 DIRTY-TREE`.
- **Verdict scope:** both runs used production code head `845bc68a8157`; `DIRTY-TREE` reflects the uncommitted V evidence/friction edits in `plans/psx-cdrom-dma-impl.md`, not a skipped or changed code gate. `final-verify` was INCOMPLETE and `final-verify-2` failed because the host filesystem filled; those host failures are in the friction log and are not reused as code verdicts. The successful runs above are the merge evidence. Real-hardware validation was not run, and no merge was performed.

PASS merge-check-2 exit=0 head=d8476a11e683 seconds=49
PASS merge-psx-suite-1 exit=0 head=d8476a11e683 seconds=750
PASS merge-verify-1 exit=0 head=d8476a11e683 seconds=2572

- **Main reconciliation:** `origin/main@c2162a0d266103447c7d5ab0aac5081018806a3f` was merged at `d8476a11e6839cb4bcedadf60348cf28b1bbd441`. The only conflict was the add/add unsafe-baseline decision record; the combined record preserves both the `usrlib` 73 → 74 mutex-guard raise and the `arch/mips/psx` 29 → 30 DPCR raise. The M0–M4 production files, benchmark SHAs, values, threshold warnings, and open busy-load todo are unchanged.
- **Fresh gate:** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet merge-check-2 cargo xtask check` → `PASS merge-check-2 exit=0 head=d8476a11e683 seconds=49`.
- **Fresh PSX suite:** after a fresh `cargo xtask build psx` stripped 56 user ELFs, `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 merge-psx-suite-1 env ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/swift-garden/target/rosx-psx/release/psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1` → `PASS merge-psx-suite-1 exit=0 head=d8476a11e683 seconds=750`. The log includes `the_psx_disc_files_match_the_host_bytes ... ok` and `cd_rom_flow`: 2 passed, 0 failed.
- **Fresh full verification:** `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 merge-verify-1 cargo xtask verify` → `PASS merge-verify-1 exit=0 head=d8476a11e683 seconds=2572`. The log ends with `==> verify: gate, build, integration on every arch, and boot-test all green`, `exit=0`, and `boot-test: 26 checkpoints, 0 failures, 0 skipped`.
- **Verdict scope:** the three fresh runs are clean exact-head runs on `d8476a11e6839cb4bcedadf60348cf28b1bbd441`. The earlier `final-verify-3` and `final-psx-suite` remain historical evidence for production head `845bc68a8157`. A later documentation-only commit that records this evidence can make the verdict script report `STALE-HEAD` relative to that later branch head; it does not change the code head covered by these runs. Real-hardware validation was not run, and no merge was performed.

**Main reconciliation checklist answers:**

1. **Documents:** the combined unsafe decision record, this evidence log, and the PSX architecture ownership claims agree; no architecture claim was changed by the conflict resolution.
2. **Layers:** no production layer, dependency arrow, or concrete lower-layer type was added by the reconciliation; incoming `main` changes remain mainline scope.
3. **Routing and release:** no resource route changed. The kernel still owns `DPCR`, `cdd` still uses only its `IO_POOL` grant, and DMA completion remains polled with `BFRD` disarmed on success or failure.
4. **Cost:** conflict resolution adds no guest runtime cost. The fresh gate, PSX suite, and full verify measure the existing implementation; no new performance claim is made.
5. **Contracts:** the reconciliation adds no `system`/`protocol/*` ABI or wire change, third-party dependency, scheduler/retry change, bus-timing change, or 486-floor change beyond the incoming `main` commits.
6. **Numbers:** all M0–M4 benchmark SHAs, values, percent differences, and threshold warnings remain unchanged. The new exact-head gate and suite verdicts are listed above; no final-head timing measurement is claimed.
7. **x86_32:** the branch adds no x86_32 runtime code. The fresh full verification on `d8476a11` includes the x86_32 gate and integration coverage.

## Review 6583688405

- **5116855115 (`apps/cdd/src/main.rs`):** replaced the shared `as_ptr()` DMA target with `buffer.0.as_mut_ptr() as usize as u32`; the transfer still uses the existing aligned buffer and compiler fences, and this adds no `unsafe` token.
- **5116855119 (`apps/cdd/src/lib.rs`):** updated `docs/decisions/psx-cdd-wake-up-preemption.md` to describe whole-sector DMA, BFRD disarming, the retained header check, removed post-copy checks, and the 6.7 ms double-speed period.
- **5116855122 (`plans/psx-cdrom-dma-impl.md`):** recorded the M4 three-run A/B choice as a deviation from the general five-trial load measurement; no additional benchmark runs were made.
- **5116855126 (`docs/architecture/psx.md`):** now says `cdd` holds the CD and channel 3 windows for the daemon's life and removes the incorrect “reserved” wording.
- **Verification:** `cargo test -p cdd -- --test-threads=1` passed 28/28. `review-check-2` passed on `df9a5bf3a0c4` in 43 s; `review-psx-suite-1` passed on the same head in 757 s, including `the_psx_disc_files_match_the_host_bytes`. `review-verify-1` failed with exit 101 in 77 s because the host filesystem filled during `rxfat` host-image tests. `review-verify-2` later failed with exit 101 in 346 s in `disk_boot`’s malformed-conf case. The quick focused `disk_boot` reruns did not produce a boot transcript and are not cited as verification; the full-verify failures remain disclosed.

## Review 6584409693

- **5117445741 (`plans/psx-cdrom-dma-impl.md`):** recorded GitHub Actions run `53159669285` for head `60887ea3747f506acd7f42f1e16083c026078cc6` (`https://github.com/rghisi/rosx/actions/runs/53159669285`). `Unit Tests`, all listed kernel builds, `Integration Tests (x86_64)`, `Integration Tests (x86_64-mmu)`, `Integration Tests (x86_32)`, `Integration Tests (riscv64)`, `Integration Tests (riscv32)`, `Integration Tests (psx)`, and `Custom BIOS Bootloader` completed `success`; `Create Release` was `skipped`. This is CI evidence for the failed local `disk_boot` case, not a local passing `cargo xtask verify` and not proof of the failure's cause.
- **Review-body documentation corrections:** the PR body now identifies `df9a5bf3` as the current production-code head, subsequent V commits as documentation-only, and uses the milestone gate names recorded in this log.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the first temporary guest-time helper returned at a stale prompt and captured only the echoed command | ENV-TRAP | 3 measurement reruns
M0 | load trial 2 asserted spinner liveness through ps, which itself failed under load | ENV-TRAP | 1 invalid trial; removed the assertion
M0 | load trial 3 was cancelled while its wrapper waited for another worktree's verify | ENV-TRAP | trial not run; rerun required
M0 | the first spike transcript test failed to compile because of an unused mut binding | UNGUARDED | 1 compile fix
M0 | the first DPCR transcript was emitted before SIO initialization and was invisible to the harness | ENV-TRAP | moved the temporary enable after sio::init and reran
M0 | load trial 3b returned exit 4 because another xtask verify was live | ENV-TRAP | trial not run; queued again
M1 | initial check-style reported arch/mips/psx unsafe count 30 against baseline 29 | TASK | recorded the planned baseline raise and decision record
M2 | the first converted fake-drive test run did not compile because read_data and the old sector-position fields remained | TASK | completed the whole-sector DMA fake and replaced obsolete byte-copy assertions
M2 | the first full PSX suite attempt returned exit 4 because another xtask was live | ENV-TRAP | suite not run; queued again
M2 | the second queued PSX suite attempt also returned exit 4 after the quiet-host wait | ENV-TRAP | 1800 s waiting; the third attempt ran after the external verifies exited
M3 | the first timing attempt could not write its harness output because the root filesystem was full | ENV-TRAP | removed a dead-PID PCSX tmpfs file and this worktree's incremental cache; trial not run
M3 | a second timing attempt hit the same full-filesystem output failure | ENV-TRAP | cleared dead PCSX tmpfs state and regenerable incremental caches; trial not run
M4 | the cleaned PSX suite failed before running tests because rust-lld received SIGBUS with only 32 MiB free on the root filesystem | ENV-TRAP | cleared dead PCSX tmpfs state and regenerable incremental caches; rerun required
V | final-verify aborted and could not write its verdict because the root filesystem filled | ENV-TRAP | preserved live emulator state, cleared regenerable incremental caches, and queued a rerun
V | the second verify attempt also failed with rustc IO failure because the filesystem was full | ENV-TRAP | removed idle worktrees' regenerable target/debug directories; 9.4 GiB free before rerun
V | origin/main and the branch added different records at the same unsafe-baseline decision path | TASK | combined both records and retained both baseline counts
V | the root filesystem had 628 MiB free before full verification | ENV-TRAP | removed this worktree's regenerable target/debug/incremental cache; full verify then passed
V | the first unsafe-record check during the in-progress merge included incoming mainline tokens | ENV-TRAP | reran after the merge commit with the correct merge base
V | review-verify-1 failed in rxfat host-images because the root filesystem was full | ENV-TRAP | preserved the log and cleared regenerable target/debug caches before review-verify-2
V | review-verify-2 failed the malformed-conf disk_boot case and focused reruns were inconclusive | TASK | retained the failure logs and made no unrelated boot-code change; full verify remains failed
