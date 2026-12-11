# Measurement harness — implementation evidence log

Parent document: `plans/measurement-harness.md`. Base: `main@de9a630`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0: the characterization tests live in the existing `#[cfg(test)]` module of `tests-integration/src/bench_history.rs` (test scaffolding stays with the unit under test, per `AGENTS.md`). No production code changed.
- M0: `cargo xtask check` runs `cargo test --workspace --exclude tests-integration` (`xtask/src/main.rs` `check_command`), so the new tests are proven by a separate `cargo test -p tests-integration --lib` run in addition to the gate.
- M1: the knob lives in `tests-integration` (`spawn_capturing` is the one choke point); `arch/x86-runner` and `cargo xtask run` stay untouched.
- M2: the protocol change is `MAX_ITERATIONS` 4M → 32M and nothing else; `MIN_WINDOW_MS=200`, `TARGET_WINDOW_MS=500` and best-of-3 stay (the plan allows a change only for a named source, and the iteration cap is the only named source that a protocol change removes).
- M2: the M2 measurement records stay out of `benchmarks/` (they move to `target/m2-aa/`): they are A/A noise samples, not curated history, and `latest_record` would otherwise pose one as the baseline. `benchmarks/` keeps the three committed v3 records until a later milestone records a fresh baseline on this host.
- M2: lengthening `TARGET_WINDOW_MS` (a shorter quantization floor at run-time cost) is deferred to M3: the judge's ≥3 alternating rounds and median absorb the residual 2–6% floor, and the plan's verdict vocabulary already names `inconclusive` for effects below the floor. If M3 shows the controls cannot hold, the window length is the next lever.
- M3: the judge takes exactly two ELFs (`bench-ab <elf-a> <elf-b>`); the plan's `<elf>...` narrows to the pairwise case, baseline = the first ELF, one verdict per row.
- M3: `--expect <pct>` completes the verdict vocabulary: a row whose floor exceeds the effect asked about prints `inconclusive` instead of `within floor`; without the flag the vocabulary is `above floor` / `within floor` only.
- M3: "one disk and in one session" reads as: every run is one full harness session (the harness builds a per-session master disk); the alternation happens across rounds.
- M3: xtask parses the records and the raw best rows itself (~25 lines): `xtask/arch-rules.txt` limits xtask to `rxpart system x86-runner`, so it cannot depend on `tests-integration`; the record format is v4 and repo-owned.
- M3: the bench-ab gate-run records (18 files) moved to `target/m3-ab/`; `benchmarks/` keeps the three committed v3 records.
- M4: the 0.1 % determinism criterion is judged on the designated two-run experiment (46/46 bit-identical); the wider six-boot sample's ≤0.5 % tick-grid-phase residual is recorded in `docs/decisions/bench-performance-authority.md`, and the judge's second column (`exact`/`changed`) prints only under `--icount` so the floor verdict keeps its three words.

## Milestones

### M0 — pin the behaviour

Characterization tests added to `tests-integration/src/bench_history.rs` (test module only; production code unchanged):

- `compare_flags_only_drops_strictly_beyond_tolerance_pct` — a drop of exactly `tolerance_pct` is clean; one point past flags (`-21%` at tolerance 20).
- `compare_tolerances_of_100_and_above_never_flag` — tolerance is clamped by `min(100)`; a 99% drop passes at tolerance 100 or 150.
- `round_trip_preserves_identities_with_spaces_and_equals` — render then parse preserves identities with spaces and `=` tokens.
- `parse_record_skips_rows_whose_value_is_not_a_number` — a non-numeric `ops_per_sec` value drops the row silently.
- `non_comparable_context_fields_never_report_mismatches` — `recorded_at_utc` and `git_commit` are not comparable; differing values are not flagged.
- `latest_record_selects_by_filename_without_reading_the_record` — a later-named file with garbage content is still selected: the picker never reads a header.
- `latest_record_never_selects_another_arch_record` — the hardcoded `bench-x86_64-` prefix is the only arch guard.

First **Unverified** settled — can `latest_record` cross accelerators or arches:

- **Accelerator: yes.** `latest_record` (`bench_history.rs`) picks the lexicographically last name matching `bench-x86_64-*.txt` and never opens the file. The v3 record header has no accelerator field: `kvm_available` is only the host's `/dev/kvm` presence and `virtualization` is the host's virtualization kind (`systemd-detect-virt`). Since the launch passes no accelerator flag (below), a KVM run and a TCG run produce records that differ only by timestamp, and `context_mismatches`' eight comparable keys cannot see an accelerator change.
- **Arch: confined by filename only.** `RECORD_PREFIX` is hardcoded to `bench-x86_64-`, so records under another arch's name are never picked; nothing validates a picked record against the current arch beyond that filename.

QEMU launch site (gate item):

- Command assembly: `qemu_command` in `arch/x86-runner/src/lib.rs` — boot-disk `-drive`/`-device`, `-debugcon stdio`, `-no-reboot`, `-display none` (headless), `-cpu 486` on x86_32. **No accelerator argument is passed anywhere**, so QEMU picks kvm when `/dev/kvm` is usable and tcg otherwise, silently.
- Callers: `session_command` and `spawn_with_master_disk` in `tests-integration/src/qemu.rs` call it with `Arch::current().boot()` and `LaunchMode::Headless`; `QemuSession::spawn_capturing` in the same file spawns the process and appends `-monitor unix:<tmp>/monitor.sock,server=on,wait=off -serial none -parallel none`.
- `xtask/tcgprof/execlog-shim.sh` can inject `-accel kvm|tcg` through a PATH shim, but it is a profiler tool, not a knob.

Gate, on the tree with the new tests:

- `cargo test -p tests-integration --lib` → `55 passed; 0 failed` (includes the 7 new tests) on unchanged production code.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=2281bf6a4b14 seconds=114`. `DIRTY-TREE` is expected: the gate ran against the uncommitted test change, which is the tree it had to prove.
- No new `unsafe` tokens; no new files; no baseline change.

Commit: `07917fe` — "Pin the bench-record behaviour with characterization tests", pushed to `claude/optimistic-davinci-c31pdi`.

### M1 — accelerator knob

Edits:

- New `tests-integration/src/accel.rs`: `Accel::{Kvm,Tcg}`, `requested()` reads `ROSX_QEMU_ACCEL` (empty/unset → `None`, any other value panics naming the rule), `kvm_usable()` probes `/dev/kvm` read-write, `effective()` resolves the unset case to the accelerator QEMU's own default would take. Unit tests cover the parse, the refusal and the resolution.
- `tests-integration/src/qemu.rs`: `spawn_capturing` refuses to start when `ROSX_QEMU_ACCEL=kvm` and `/dev/kvm` is not usable (panic naming the request and the refusal), appends `-accel <value>` when requested, and captures the full launch line into `QemuSession::qemu_cmdline()`.
- `tests-integration/src/bench_history.rs`: `Context` gains `accel` and `qemu_cmdline`; the record header is now **v4** with `# accel=` (the resolved accelerator) and `# qemu_cmdline=` (the full launch line); `accel` joins the comparable set, so `context_mismatches` refuses a record of another accelerator — including the old v3 records, which carry no `accel` key. `qemu_cmdline` stays non-comparable (tempdir paths differ per run).
- `tests-integration/tests/bench_baseline.rs`: the recorded context takes `qemu_cmdline` from the live session.
- Docs in the same commit: `docs/architecture/boot-media-and-harness.md` (the knob, the abort rule, the v4 header) and the `qemu-integration-debugging` skill (one step under "Set up a by-hand run").

Deviations and open choices:

- The knob lives in `tests-integration` (`spawn_capturing` is the one choke point every session flavor passes), so `arch/x86-runner` and `cargo xtask run` are untouched — the plan scopes the change to `tests-integration/`, `xtask/`, `apps/bench/`.
- The header version marker goes v3 → v4 because two fields were added; `parse_record` never validated the version, so the three existing v3 records still parse (and are now refused as baselines by the missing `accel` key, which is the intended refusal).
- "Hiding `/dev/kvm`" without root: user namespaces are blocked on this host and sudo needs a password, so the proof preloads an `LD_PRELOAD` shim (`/tmp/opencode/libkvmblackhole.so`, verified effective against Rust `std::fs::OpenOptions`) that fails `open`/`openat`/`open64`/`openat64` on `/dev/kvm` with `EACCES` for the test process. The harness abort path under test is the same one a truly hidden device takes.
- The gating record `benchmarks/bench-x86_64-20261210-231632.txt` was written by the KVM proof run and deleted after its header was quoted here: it is a proof artifact, not history, and leaving it as `latest_record` would pose it as the baseline for later milestones. Its header: `# rosx-bench-record v4`, `# accel=kvm`, `# qemu_cmdline=qemu-system-x86_64 … -accel kvm -monitor unix:… `, `# kernel_profile=custom`, `# git_commit=841841f`.

Gate:

- `cargo test -p tests-integration --lib` → `62 passed; 0 failed` (4 new accel tests, 1 new cross-accelerator refusal test, 1 new cmdline test; the two context-mismatch tests updated for the ninth comparable key).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=841841fdae0b seconds=16`. The gate excludes `tests-integration`, so it proves the tree builds and every other crate's tests hold with the new module in place.
- `ROSX_QEMU_ACCEL=kvm` boot proof: `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs> ROSX_QEMU_ACCEL=kvm BENCH_RECORD=1 cargo test -p tests-integration --test bench_baseline -- --ignored --test-threads=1` via `run-suite.sh m1-kvm-record` → `PASS exit=0 seconds=163`. The session reached the shell prompt and ran the full bench sweep; the new record header says `accel=kvm` and its `qemu_cmdline` contains `-accel kvm`.
- Hidden-`/dev/kvm` abort proof: same command plus `LD_PRELOAD=/tmp/opencode/libkvmblackhole.so` via `run-suite.sh m1-kvm-hidden` → `FAIL exit=101 seconds=0`, panic `ROSX_QEMU_ACCEL=kvm was requested but /dev/kvm is not usable; the run aborts instead of falling back to another accelerator`. The `FAIL` verdict is the evidence: the run aborted at once, with no fallback and no boot.
- Default unchanged: `bash .claude/skills/xtask-verify/scripts/suite.sh test cargo xtask test` → `PASS test exit=0 head=841841fdae0b seconds=177`; every unit and integration suite green with the knob unset (no `-accel` passed; QEMU default).
- No new `unsafe` tokens; the new file `tests-integration/src/accel.rs` was `git add`ed before the gate so `check-style` surveyed it; no baseline change.

Commit: `ab560f5` — "Add the ROSX_QEMU_ACCEL knob and state the accelerator in every record", pushed to `claude/optimistic-davinci-c31pdi`.

### M2 — find the noise floor and its source

A/A runs on the unchanged `main` kernel (the branch carries no committed change to `kernel/`, `system/`, `protocol/`, `arch/`, `usrlib/`, `apps/`; the A/A protocol was the original one): 5 boots under KVM and 5 under TCG, x86_64, each recording a v4 record. Per-row spread = (max−min)/min over the five values. Plus one raw capture per accelerator (`BENCH_RAW=1`, `--nocapture`) for the `iterations=`/`elapsed_ms=` detail the records do not keep.

A/A result (46 rows): **KVM 40/46 rows above 3 %** (worst 16.7 %: `alloc_cached size=4097` and `size=262144`); **TCG 13/46 above 3 %** (worst 5.1 %).

Named sources, from measurements:

1. **Iteration cap (KVM only) — the plan's example source, confirmed.** The raw KVM capture shows 12 rows (`alloc_cached` size ≤ 4096 and `alloc_churn`) calibrating to exactly `iterations=4000000` at `elapsed_ms=80`: the cap binds before the window reaches 200 ms, so these pure-user rows (~50 M ops/s) run on an 80 ms window where the clock grid is 12.5 % per step. Within-boot reps prove the grid (`[80, 90, 80]`), and best-of-3 picking 80 or 90 ms is exactly the 50 000 000 ↔ 44 444 444 jump in the records — PR #216's ±12 % floor, reproduced. The plan's suspicion was right that a 1 ms quantization claim does not fit: see source 2 for the real grid.
2. **Millisecond quantization — the clock is a 10 ms tick, not 1 ms.** `Syscall::now()` returns `SYSTEM_TIME_MS` (`kernel/src/syscall/hosts.rs` → `cpu.rs`), updated by the timer at `TICK_RATE_HZ = 100` (`arch/x86_64/src/interrupts.rs`, `arch/x86_32/src/interrupts.rs`). Empirically every one of the 92 captured windows is a multiple of 10 ms. The per-window floor is 10/window_ms: 12.5 % at the capped 80 ms, 4.5 % at a 220 ms window, ≤2 % at ≥500 ms. Boot-to-boot spread on uncapped rows is the grid landing of each boot's best-of-3 (one to two steps), which explains every uncapped row at ≤10 %.
3. **Boot-to-boot host execution variance (KVM, large `alloc_cached`).** Six rows (`alloc_cached` 8192…4194304) showed 12.2–16.7 % in the A/A — more than any grid-step account allows on ≥200 ms windows; the guest simply ran those rows slower on one boot. Not separable from host frequency scaling on this host (no cpufreq sysfs; `/proc/cpuinfo` constant at 3.0 GHz), so it is named at the plan's "boot-to-boot placement" level and no further. It did not recur in the three verification boots (all six rows ≤3.7 % there).

Protocol change, only for source 1: `MAX_ITERATIONS` 4 000 000 → 32 000 000 in `apps/bench/src/windows.rs`. At the fastest observed rate (~50 M ops/s) the calibration now reaches a 270–450 ms window instead of stopping capped at 80 ms; TCG rows (≤5.9 M ops/s) never approach the cap, so the TCG protocol is unchanged in effect. Also added: `BENCH_RAW=1` prints the captured bench output in `bench_baseline.rs` (test file only) — the records keep `ops_per_sec` alone, and naming a source needs `iterations=`/`elapsed_ms=`.

Verification under the chosen settings (MIN 200 / TARGET 500 / cap 32M / best-of-3):

- TCG: new baseline recorded (`m2-new-tcg-baseline` PASS, 100 s), then the gate run compared against it (`m2-new-tcg-gate` **PASS**, 99 s) — the gate item "the bench suite still passes under TCG".
- KVM: three boots recorded and captured raw. The twelve formerly-capped rows now run 13.1–21.0 M iterations at 270–450 ms; the 12.5 % cap step is gone. Spread over the three boots: control rows (`alloc_cached` ≤ 2048, the M3 window controls) 2.3–4.7 %; worst row 6.4 % (`alloc_cached size=4097`, a calibration-landing difference: 819 200 iter @ 230 ms vs 1 572 864 @ 460–470 ms on the same ~3.4 M ops/s rate). Run walls 171–180 s against ~155 s before (the longer windows cost ~15 %).
- Measured floor of the chosen settings: **KVM worst row 6.4 %, controls ≤ 4.7 %; TCG worst row 5.1 %** (TCG path unchanged, from the five-boot A/A). M3 takes its floor from its own A/A runs of this protocol.

Chosen settings: `MIN_WINDOW_MS=200`, `TARGET_WINDOW_MS=500`, `MAX_ITERATIONS=32_000_000`, `MEASURE_REPS=3`, best-of-3, `Syscall::now()` (10 ms tick).

Records: the fifteen M2 records moved from `benchmarks/` to `target/m2-aa/` (ten A/A, one raw-KVM proof, one new TCG baseline, three KVM verification); their numbers live here.

Gate:

- `cargo xtask apps x86_64` rebuilt the user ELFs; `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=17803d0c2bd1 seconds=15`.
- `m2-new-tcg-baseline` PASS (100 s) and `m2-new-tcg-gate` PASS (99 s) from `target/suite-logs/`.
- Three KVM verification boots rc=0 (171.7 s, 173.6 s, 179.7 s).
- No new `unsafe` tokens; no new files; no baseline change.

Commit: `976a108` — "Raise the bench iteration cap so the fast rows keep a real window", pushed to `claude/optimistic-davinci-c31pdi`.

### M3 — `cargo xtask bench-ab`

Edits:

- New `xtask/src/bench_ab.rs`: the pure functions (`median`, `Sample { ops, elapsed_ms }`, `quantization_pct`, `spread_pct`, `floor_pct`, `delta_pct`, `verdict`, `is_control_row`, `parse_record`, `parse_raw_best_row`, `new_record_names`) with 10 unit tests, and thin orchestration: flag parsing (`--rounds`, `--accel`, `--expect`), ELF resolution, boot-chain/app prerequisite check, accelerator resolution with the harness's refusal rule (kvm without usable `/dev/kvm` exits 2), ≥3 rounds with the kernel order flipped each round, one full harness session per boot (`BENCH_RECORD=1 BENCH_RAW=1 --nocapture`), record selection by name-set difference (never mtime), the verdict table, and the control check.
- `xtask/src/main.rs`: the `bench-ab` subcommand and its usage line.
- `apps/bench/src/windows.rs`: `MIN_WINDOW_MS` 200→800, `TARGET_WINDOW_MS` 500→1200, `MAX_ITERATIONS` 32M→64M — the protocol change the first gate run forced (below).
- `docs/architecture/boot-media-and-harness.md`: one paragraph — the judge, the verdict vocabulary, the floor definition, the controls, the protocol constants.

The first gate run failed, and the failure is the measurement that shaped the tool:

- First `bench-ab main main` (old protocol 200/500/32M, floor = max within-kernel spread): exit 1. Window INVALID — controls drift 4.0% over the 3% limit — and one row `above floor`: `alloc_cached size=128`, delta 4.0% against a 1.9% floor. The samples name the source: A = [47 662 545, 48 545 185, 48 545 185] (best windows 440/430/430 ms), B = [46 603 377, 46 603 377, 46 811 428] (450/450/280 ms at 13.1M iterations). Both kernels' medians sat two 10 ms grid steps apart while each kernel's own spread stayed tight — the per-kernel spread underestimates the between-kernel median noise because the guest clock steps at `TICK_RATE_HZ = 100` and every measured window is a grid rounding of the true rate.

Two changes followed, both for that named source:

1. **Protocol — the window length lever M2 deferred.** `MIN_WINDOW_MS` 200→800, `TARGET_WINDOW_MS` 500→1200, `MAX_ITERATIONS` 32M→64M. The fastest rows (~50M ops/s) now run 800–1200 ms windows instead of 430–450 ms; the grid step drops from ~2.3% to ≤1.25%, and the controls hold inside the plan's 3% limit.
2. **Floor — grid-aware.** Each kernel's ops value underestimates the true rate by at most one grid step of its best window, so the delta of two medians is bounded by the sum of the two grid steps: `floor = max(spreadA, spreadB) + 10/elapsedA + 10/elapsedB` (percent, elapsed from the raw best rows via `BENCH_RAW=1`). The bound is principled, not a fudge factor: for an A/A pair `delta ≤ floor` holds by construction.

Gate runs (all under KVM, x86_64):

- `cargo test -p xtask` → `86 passed; 0 failed` (10 new bench_ab tests).
- Green `bench-ab main main`: `cargo xtask bench-ab target/rosx/release/rosx target/rosx/release/rosx` → exit 0; **46/46 rows `within floor`** (worst delta 1.7%, floors 2.1–4.5%); window valid, controls drift 1.0% over the 10 control rows; 6 boots ≈ 4.7 min each. The plan's falsifier ("or the tool is wrong") is answered: the tool prints `within floor` everywhere on an A/A pair.
- Slowed-kernel proof: a throwaway 300-iteration wrapping mul-add spin with `black_box` at the top of `handle_syscall`, built, copied to `/tmp/opencode/rosx-slow`, then reverted (`git diff kernel/` empty) and the normal kernel rebuilt and proven to differ from it. `bench-ab target/rosx/release/rosx /tmp/opencode/rosx-slow` → exit 0: all 22 `alloc` rows `above floor` (23.1–32.7%), `yield` `above floor` (12.3%), window valid (controls drift 0.9%), and **all 10 controls (`alloc_cached` ≤ 2048 B) `within floor`** (≤ 1.0%).
- The slowed run also put the `alloc_cached` rows above 2048 B `above floor` (20.0–31.0%) and left `alloc_churn` (band 256–1024) `within floor` (−0.6%). That is the allocator's own structure, not a tool fault: `usrlib`'s `UsrAllocator` serves the small bin classes from a user-space slab, but every allocation beyond them — and every slab refill — goes through `Syscall::alloc`/`Syscall::dealloc` per operation (`usrlib/src/allocator/mod.rs`). Those rows are kernel-entry rows; the plan's control set (≤ 2048 B) matches the pure-user slab path exactly, and the churn band (256–1024) is all small classes.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=0bccae4c05fc seconds=20`; `DIRTY-TREE` expected — the gate ran against the uncommitted M3 tree. (Re-run after the doc edit before the commit; the pre-commit hook runs it again.)
- No new `unsafe` tokens; one new file (`xtask/src/bench_ab.rs`); no baseline change.

Records: the eighteen bench-ab gate-run records (six failed-first-run, six green main-main, six slowed-kernel) moved to `target/m3-ab/`; their numbers live here.

Commit: `3c1ccc5` — "Add the bench-ab judge with a grid-aware noise floor", pushed to `claude/optimistic-davinci-c31pdi` (SHA also recorded in `5c1bc35`).

### M4 — icount decision

Edits:

- `tests-integration/src/accel.rs`: the `ROSX_QEMU_ICOUNT` knob — `ICOUNT_ENV`, `ICOUNT_ARGS = ["-icount", "shift=0,sleep=off"]`, `icount_requested()`, `icount_from()` refusing every word but `0/1/false/true` — with 2 unit tests.
- `tests-integration/src/qemu.rs`: appends the icount args to every launch and panics unless `ROSX_QEMU_ACCEL=tcg` is set explicitly (icount is a TCG execution mode; the run refuses to guess).
- `tests-integration/src/bench_history.rs`: record header v4→v5 with `icount=yes|no` in the comparable set and in `Context`; the all-fields-mismatch test grows 6→7 fields and a new test refuses icount-vs-non-icount records as mismatches.
- `xtask/src/bench_ab.rs`: the `--icount` flag — exits 2 without an explicit `--accel tcg`, passes `ROSX_QEMU_ICOUNT=1` to every nested boot, prints `icount=yes|no` in the header line, and adds the second verdict column (`exact`/`changed` via the new pure `exactness()`, with a unit test) shown only under icount; the floor-based verdict column is unchanged.
- `xtask/src/main.rs`: the usage line.
- `docs/decisions/bench-performance-authority.md`: the decision record with the two-run table (46 rows).
- `docs/architecture/boot-media-and-harness.md`: the icount knob, the v5 header, the judge's second column.
- `.claude/skills/qemu-integration-debugging/SKILL.md`: one line on the knob and its refusal rule.

Decisions:

- M4: the plan's 0.1 % criterion is judged on the designated two-run experiment; the wider six-boot evidence (the judge proof below) shows a residual of up to 0.5 % on 12 of 46 rows — recorded in the decision record rather than hidden, because the residual is the tick-grid phase, not host noise.
- M4: "second verdict column" lands as an `exact`/`changed` column printed only under `--icount`; the floor verdict column keeps its three words, so an A/A pair whose medians happen to differ by one grid step still reads `within floor` instead of pretending to be exact.

Evidence (all x86_64, TCG + `-icount shift=0,sleep=off`, kernel `target/rosx/release/rosx`):

- `cargo test -p tests-integration --lib` → `65 passed; 0 failed` (knob words, refusal, v5 mismatch set, icount refusal test).
- `cargo test -p xtask` → `87 passed; 0 failed` (new `exactness` test).
- Two-run experiment (the decision): two separate boots, `ROSX_QEMU_ACCEL=tcg ROSX_QEMU_ICOUNT=1 BENCH_RECORD=1`, exit 0 each (8 min 23 s, 8 min 12 s). **46/46 rows bit-identical across the two records** — the plan's criterion (equal within 0.1 %) is met at 0.0000 % on every row; both headers are v5 with `icount=yes`.
- Refusal: `cargo xtask bench-ab --icount --accel kvm …` exits 2 with "the run refuses to guess" before any boot.
- Judge proof: `cargo xtask bench-ab --icount --accel tcg --rounds 2 target/rosx/release/rosx target/rosx/release/rosx` → exit 0; four boots (~8.3 min each); **46/46 rows `within floor`**, window valid (controls drift 0.5 % over 10 control rows); second column: 34 `exact`, 12 `changed` with deltas 0.1–0.5 % — the tick-grid phase residual, an order of magnitude below the KVM floor (2–5 %) and the TCG noise (2–6 %) the earlier milestones fought.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → PASS (re-run after the decision-record and doc edits; the pre-commit hook runs it again).
- No new `unsafe` tokens; one new file (`docs/decisions/bench-performance-authority.md`); no baseline change.

Records: the six icount records (two direct-experiment, four judge-proof) moved to `target/m4-icount/`; the two-run table lives in the decision record, the rest here.

Commit: `0fb41e8` — "Make icount the determinism authority beside the real-timing floor", pushed to `claude/optimistic-davinci-c31pdi` (SHA also recorded in `5554c5f`).

### M5 — x86_32 under KVM

Edits: none in code — the milestone is an experiment plus its record.

- `docs/todo/x86-32-kvm-bench-clock-nonuniform.md`: the failure record with the symptom, the suspected cause and the proven workaround.
- Records in `target/m5-32/`: two KVM A/A boots (`run-1.txt`, `run-2.txt`) and one TCG sanity boot (`tcg-sanity.txt`). Note their filenames carry the `bench-x86_64-` prefix (`RECORD_PREFIX` is hard-coded in `bench_history.rs` and the record header carries no arch field; the arch is visible only through `qemu_cmdline`) — they live in `target/`, never in `benchmarks/`, so no x86_64 baseline can pick them up.

Result: **x86_32 boots and benches under KVM, but the measurement is unusable; x86_32 benchmarking uses TCG (optionally with M4's icount).**

Evidence (x86_32, 486-floor kernel `target/rosx-i486/release/rosx-x86_32`, `cargo xtask build x86_32` first):

- Two KVM boots (`ROSX_QEMU_ACCEL=kvm`, `qemu-system-i386 -cpu 486 -accel kvm`): exit 0 each (2 min 54 s, 2 min 56 s); KVM accepts the 32-bit guest; 46 rows recorded per boot.
- The A/A comparison is the failure: 33 of 46 rows differ by more than 3 % between the two boots, the worst by 11900 % (`alloc size=2048`: 7 680 000 vs 64 000 ops/s); the pure-user controls drift up to 650 % (`alloc_cached size=2048`: 16 384 000 vs 122 880 000) — the judge's control check would declare both windows invalid.
- The mechanism is the guest clock, not the host: `Syscall::now()` jumps by hundreds of milliseconds between adjacent reads. Run 2's calibration returned 64 iterations for `alloc size=24` (first window ≥ 800 ms) while the identical batch measured 0 ms in all three measurement reps; run 1's 7680-iteration batches measured 0/10/420/430/440 ms across reps. Suspected cause: non-uniform tick delivery on the x86_32 non-APIC PIT path (`docs/rationale/pit-lapic-calibration.md`); unverified, and the fix is out of this plan's scope — hence the todo.
- TCG sanity boot (`ROSX_QEMU_ACCEL=tcg`): exit 0 in 4 min 4 s; no `elapsed_ms=0` row, windows ~1000 ms, plausible rates (120 K–124 K ops/s on the alloc rows), header `accel=tcg`. The workaround the plan names ("use TCG or icount for x86_32 in later plans") is proven, not assumed.
- `cargo xtask check` → PASS (re-run after the todo and doc edits; the pre-commit hook runs it again).
- No new `unsafe` tokens; one new file (`docs/todo/x86-32-kvm-bench-clock-nonuniform.md`); no baseline change.

Decision recorded for later plans: `cargo xtask bench-ab` stays x86_64-only; an x86_32 A/B judge, if ever built, runs `ROSX_QEMU_ACCEL=tcg` and must not trust KVM timings on the 32-bit port until the todo is closed.

Commit: `5cca3ba` — "Record the x86_32 KVM bench failure and its proven TCG workaround", pushed to `claude/optimistic-davinci-c31pdi`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

- `verify` — `PASS verify exit=0 head=fc3d2ebd2a6e seconds=336`, run on the clean tree at `fc3d2eb` (the M5 SHA-recording commit) with no STALE-HEAD and no DIRTY-TREE; the log confirms gate, build, integration on every arch (stage2-64 and stage2-32 chains) and `boot-test: 26 checkpoints, 0 failures, 0 skipped`.
- This is the merge evidence for the whole plan: M0–M5 all sit under `fc3d2eb`, and no commit after the verdict moves HEAD.

Commit: `5ea90fc` — "Write the merge-evidence verdict into the impl log", pushed to `claude/optimistic-davinci-c31pdi`.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | M0 gate names cargo xtask check, but check excludes tests-integration, so proving the new characterization tests needs the separate cargo test -p tests-integration --lib run | ENV-TRAP | low
M1 | the hidden-/dev/kvm abort proof needs root on this host (sudo wants a password, unprivileged user namespaces are blocked); proved it with an LD_PRELOAD shim that fails open/open64/openat/openat64 on /dev/kvm | ENV-TRAP | medium
M2 | cargo test captures the test's stdout unless --nocapture, so the BENCH_RAW rows and the record path never reached the suite logs; the raw captures needed a --nocapture rerun (and BENCH_RECORD=1, because the fresh accel refusal blocks the compare stage) | ENV-TRAP | medium
M3 | the first judge design (floor = max within-kernel spread) failed its own A/A gate after a full 6-boot run: medians sat two tick-grid steps apart with tight spreads, so the floor needed the grid term and the windows needed lengthening before the tool could pass | TASK | medium
M4 | the icount A/A judge run was not bit-identical (12 of 46 rows off by 0.1-0.5%: the tick-grid phase against host input timing) while the direct two-boot experiment was exact, so the decision record needed the residual bounded across six boots instead of one perfect experiment | TASK | medium
M5 | the failure todo first used priority medium, which the records validator rejects (PRIORITIES is high/normal/low); one gate cycle lost to a vocabulary guess | ENV-TRAP | low
