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
| **sum (45 apps)** | **2065360** | **1944640** |

(The first M0 measurement summed 2077648 / 1956928; that figure included the three cargo directories `build`, `examples` and `incremental` in the output dir at 4096 bytes each. The 45-app sums above are the baseline V compares against.)

ROM images: `target/rosx-user/rom.img` = **616985** bytes (x86_64); `target/rosx-i486-user/rom.img` = **592089** bytes (x86_32).

Existing usage-text survey (input to M1–M4): `arp`, `ata`, `attach`, `cp`, `exiter`, `format`, `ip`, `mkdir`, `mount`, `ne2k`, `pci`, `rmdir`, `rm`, `tcp` print ad-hoc usage lines; `ip`, `ata`, `ne2k`, `arp`, `pci` print `unknown subcommand: x`; `stress` prints `Unknown test: … (available: …)`; `bench` has the same shape via its `Err(unknown)` arm.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=a4e029c91f67 seconds=38`. The gate is green on the unchanged tree.
- `cargo test -p usrlib` → 52 + 3 passed, 0 failed. usrlib hosts host tests; a pure help module fits.
- Exiter integration case on both arches (target `boot_and_exit_status`, by-hand with `ROSX_KERNEL_ELF` from `by-hand-env.sh`, `--test-threads=1`): x86_64 `1 passed` in 7.27s; x86_32 `1 passed` in 7.18s. `usage: exiter [code|panic]` + exit 2 holds on both.

This proves: the plan's factual base is correct with one count corrected (22 apps, not ~20), no size limit is near, and the exiter usage line the plan must keep byte-identical is pinned by a passing case on both arches.

Commit: `e1c8cd2`.

### M1 — the helper and its first callers

Edits:

- New `usrlib/src/help.rs`: `Spec`, `Command`, `Topic`, `wants_help`, `render`, `usage_error` — pure functions over `alloc::string::String`, no syscalls, host-testable. Usage lines are stored without the `usage:` prefix and without a trailing newline; `usage_error` re-adds the prefix so the first line stays byte-identical to the old ad-hoc lines, and the `try: <app> help` line follows. A known topic renders `<app> <command> - <summary>` plus its `usage:` line; an unknown topic renders `unknown help topic: x` then the overview. Seven unit tests pin: bare call is not a help request, `help`/`help <topic>` selection, overview shape, known-topic shape, unknown-topic shape, usage-error shape, and a commands-less spec.
- `usrlib/src/lib.rs`: `pub mod help;`.
- `apps/exiter/src/main.rs`: `help` handled first; the usage error is now `help::usage_error(&SPEC)` whose first line is the old `usage: exiter [code|panic]` byte-identical; a bare call still does nothing (a meaningful default, not in the plan's goal-B list).
- `apps/cp/src/main.rs`: `help` handled first; a bare call renders the overview and exits 0 (goal B); a wrong argument count prints `usage_error`.

Deviations: none.

Gate:

- `cargo test -p usrlib` → 59 passed (52 before + 7 new), 0 failed. The help module hosts in `usrlib` with no syscalls.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS m1-check exit=0 head=e1c8cd288b0e seconds=26 DIRTY-TREE` (the dirty tree is the M1 change itself; the pre-commit hook re-runs the gate on the committed tree).
- Exiter integration case after rebuilding both boot disks: `boot_and_exit_status` x86_64 `1 passed` (7.35s); x86_32 `1 passed` (7.27s). The usage line and exit code 2 are unchanged.

Commit: `7e74581`; friction lines in `48de9d6`.

### M2 — subcommand tools

Edits: `ip`, `ata`, `arp`, `ne2k`, `pci` and `attach` each gain a `SPEC` const; `help` is handled before the service `connect()`; every `unknown subcommand` line and every usage line becomes `help::usage_error(&SPEC)`; `help <sub>` renders the command's summary and usage. The bare-call defaults stay: `ip` shows status, `ata` shows drive 0 and its MBR, `ne2k` shows the MAC, `pci` lists bus 0, `attach` lists devices.

Deviation: `arp` had no meaningful bare default — its bare call printed one long usage line. The bare call now prints `usage_error` (the same four usage lines, one per line, plus `try: arp help`). No test pinned the old line; the plan's goal-B list does not include `arp`, and the plan's keep-the-default list does not either. The old pipe-joined line is gone; the overview carries the same four forms.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` → `PASS m2-check exit=0 head=48de9d672886 seconds=17 DIRTY-TREE` (the dirty tree is the M2 change itself). This proves the six tools compile for both user targets and the workspace gate holds with the new specs.

Commit: `44eae6c`.

### M3 — file tools

Edits: `rm`, `mkdir`, `rmdir`, `mount`, `format` and `tcp` gain a `SPEC`; `help` is handled before the VFS connect; a bare call renders the overview and exits 0 (the plan's goal-B list); a wrong argument count prints `usage_error`. `ted` gains a `SPEC` and answers `help` before its connect; a bare `ted` keeps its meaningful default (an empty buffer). `format` and `rm` carry the destructive warning in their summaries.

Choices:

- `tcp` keeps `tcp::USAGE` as its parse-failure line, byte-identical, because the `tcp` lib test pins that exact string (`assert_eq!(USAGE, "usage: tcp <ip> <port> [text]")`) and the plan says to keep it as the spec's usage line. The spec's usage entry carries the same text without the `usage:` prefix, so `tcp help` and the parse-failure line show the same form. `tcp::USAGE` keeps its production caller in `main`.
- `format` keeps its old tolerance of extra arguments (it takes the first argument as the device); only the bare call changes, to the overview.

Gate:

- `cargo test -p tcp` → 5 passed, 0 failed. The parser tests and the USAGE pin are unchanged.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` → `PASS m3-check exit=0 head=44eae6cf3cc2 seconds=17 DIRTY-TREE` (the dirty tree is the M3 change itself).

Commit: `1932324`.

### M4 — test, bench and stress tools

Edits: `bench`, `fsbench`, `stress`, `threads`, `ping`, `pi`, `bulk`, `waitset`, `leaky` and `spinner` each gain a `SPEC`; `help` is handled at the top of `main` before any connect, bind or spawn. The bare-call defaults stay: `bench` and `stress` run their sweeps, `fsbench` runs all phases in `/fsbrun`, `threads` runs the safe scenarios, `ping` pings, and the rest take no arguments at all.

`usrlib::help` gains `render_with(spec, topic, commands)`: the scenario-driven tools (`bench`, `stress`) build their `Command` list from their existing tables at runtime (`scenario_commands()`), so the help list cannot drift from the real scenario set; `render` is now `render_with` over `spec.commands`. A command with an empty summary renders without the ` - summary` tail. One new unit test pins `render_with` (overview, named topic, unknown topic).

Choices:

- The dynamic `Unknown benchmark: x (available: …)` and `Unknown test: x (available: …)` lines stay as they are: they already carry the real, runtime list, and a static `usage_error` could not. The `--clock` error line stays too. These are name-resolution diagnostics, not usage text.
- `pi` keeps its `args(...)` printout (unchanged output); only the `usrlib::args()` call is hoisted into a local.

Gate:

- `cargo test -p usrlib` → 60 passed, 0 failed (59 before + 1 new).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check cargo xtask check` → `PASS m4-check exit=0 head=193232483a31 seconds=30 DIRTY-TREE` (the dirty tree is the M4 change itself).

Commit: `eb24d71`.

### M5 — daemons and zero-argument apps

Edits: the 13 daemons (`init`, `vfsd`, `blockd`, `atad`, `ipd`, `tcpd`, `ne2kd`, `pcid`, `inputd`, `ps2d`, `randomd`, `echo`, `pong`) and the 7 zero-argument apps (`mem`, `ps`, `vfs`, `snake`, `tetris`, `conway`, `shell`) each gain a `SPEC`; `help` is the first thing `main` handles, before any bind, connect, port acquire or ROM map — `/srv/ipd help` starts no second daemon and works with the service down. Every daemon summary names its role, its IPC service name, its client tool(s) and "started by init, do not run by hand" (init says "started by the kernel"). The zero-argument summaries say what the app does, its keys (snake, tetris, conway) and "takes no arguments". No bare-call behaviour changed: daemons run when called bare, the games and tools keep their defaults.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m5-check cargo xtask check` → `PASS m5-check exit=0 head=eb24d716e3a5 seconds=20 DIRTY-TREE` (the dirty tree is the M5 change itself).

Commit: `d479b6d`.

### M6 — gate and integration case

Edits:

- New `xtask/src/check_help.rs`: for every name in `system::boot_disk::APP_DIRECTORIES`, `apps/<name>/src/main.rs` must exist, contain a `usrlib::help::` call and define a `Spec`; each violation names the rule and the app. Wired into `gate_stages()` right after `check-skills` as the `check-help` stage. Four unit tests: a fixture app with a spec passes, without one it fails naming the rule and path, a missing `main.rs` is named, and the real tree has no violations.
- `tests-integration/tests/boot_and_exit_status.rs` gains the case `every_app_answers_help_and_a_daemon_help_starts_no_second_daemon`: it snapshots the `/srv` daemon PIDs via `ps`, runs `<name> help` for all 45 apps (full `/srv/<name> help` for the daemons, which are off the search path), expects each app's `usage: <name>` line and the prompt, snapshots the daemon PIDs again and requires them unchanged.

Gate:

- `cargo test -p xtask` → 113 passed, 0 failed (109 before + 4 new).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m6-check cargo xtask check` → `PASS m6-check exit=0 head=d479b6d041bd seconds=18 DIRTY-TREE` (the dirty tree is the M6 change itself); the log carries the new `check-help` stage.
- `bash .claude/skills/xtask-verify/scripts/suite.sh m6-test-x86_64 cargo xtask test` → `PASS m6-test-x86_64 exit=0 head=d479b6d041bd seconds=250`; 115 `test result: ok`, 0 failed.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m6-test-x86_32 cargo xtask test` → `PASS m6-test-x86_32 exit=0 head=d479b6d041bd seconds=251`; 115 `test result: ok`, 0 failed.

The first x86_64 run failed on my own new assertion: it compared the whole process table, and `ps` lists itself, so the `ps` task's own PID differed between the two snapshots. The comparison now covers only the `APP_DIRECTORIES` names in `Directory::Srv`, which is what the plan asks for. The rerun passed on both arches.

This proves: the gate fails an app without a help spec, every one of the 45 apps answers `help` with its usage line inside a real boot on both arches, and a daemon's help neither starts nor replaces a process.

Commit: `09007b8`; the friction line above lands in this commit.

### M7 — docs

Edits:

- `AGENTS.md`: one Invariants index line ("Every CLI app with more than one argument or option, and every daemon, answers `help` ... — `docs/architecture/cli-help.md`") and one Code style bullet carrying the same rule with the spec, the reserved word and the bare-call rule.
- New `docs/architecture/cli-help.md`: invariants first (the rule, the before-connect ordering, the zero-argument rule, the reserved word, the usage_error shape with its pinned exceptions), then the spec type, the four functions, `render_with` and the gate plus the integration case.
- `docs/architecture/shell.md`: one invariant line pointing at `cli-help.md`.
- `docs/architecture/design-review-checklist.md`: one Invariants item, "A new app ships its help spec".
- `docs/decisions/help-is-a-reserved-first-argument.md`.

Choice: the plan says the decision record carries `status: accepted`; the repo's record convention (`docs/decisions/README.md`) allows `open | decided | superseded`, so the record uses `status: decided` — the same meaning, the repo's word.

The **Unverified:** claim settles with the gate below: `check-skills` and `docs-for.sh` need no change for a new architecture doc, as long as the doc is linked from the AGENTS.md Invariants index (the `records.rs` orphan rule), which the new index line does.

Commit: `7da0e54`.

## V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head:

- First run: `FAIL verify exit=101 head=7da0e54f79ec seconds=504` — the pre-existing `vfs_hdd_flow` case hit its 60s prompt timeout; guest-output state not recorded (the log was superseded by the rerun). This is tally occurrence 2 in `docs/todo/vfs-hdd-flow-silent-vm-on-shared-runner.md`. The rerun of just that target passed: `PASS verify-rerun-vfs_hdd_flow-x86_64 exit=0 head=7da0e54f79ec seconds=13`. The failed run had not reached x86_32, so the full verify ran again on the same head.
- Verdict: `PASS verify exit=0 head=7da0e54f79ec seconds=478` — the gate, both arches' full integration and the boot test on a clean tree at the final head. This is the merge evidence. The commit that records this verdict touches only `plans/`.

Size delta against M0 (head `a4e029c` → head `7da0e54`, release profile, after the verify run's builds):

| | x86_64 | x86_32 |
|---|---:|---:|
| ROM (`rom.img`) | 616985 → 685889 (+68904, +11.2%) | 592089 → 651341 (+59252, +10.0%) |
| 45 app ELFs, sum | 2065360 → 2406232 (+340872) | 1944640 → 2222684 (+278044) |
| largest per-app growth | vfsd +10552 | vfsd +9140 |

The plan's size bar is "a growth that crosses a ROM or boot-disk limit is a stop-and-ask" — there is no ROM byte-cap and the 64 MiB boot disk holds far more; no limit is crossed, so no stop-and-ask and no threshold WARNING row. The growth is the help strings themselves: roughly 5.5–8.6 KiB per app per arch on the small apps, vfsd leading at +10.5 KiB.

## Review round 1

Two comments on PR #235, both applied in one commit.

1. **Required** (`xtask/src/check_help.rs`): the gate accepted an app whose only help trace was the import line `use usrlib::help::Spec;` — the text checks for `usrlib::help::` and `Spec` were both satisfied by an import. Fix: the gate now also requires the text `help::wants_help(` in `main.rs`; the `WITH_HELP` fixture carries a real call, and a new test pins an import-only app as a violation naming the rule.
2. **Note** (`tests-integration/tests/boot_and_exit_status.rs`): the sweep's `usage: {name}` needle could also be satisfied by a usage error, so the case did not prove the help overview rendered. Fix: the sweep now also expects `{name} - `, the overview's summary-line prefix that `usrlib::help::render` always prints and no usage error contains — one check per app instead of the reviewer's suggested "one app per class", with no summary text hardcoded.

Gate:

- `cargo test -p xtask` → 114 passed, 0 failed (113 before + 1 new).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review1-check cargo xtask check` → `PASS review1-check exit=0 head=854cbc9a737a seconds=17 DIRTY-TREE` (the dirty tree is the review fix itself); the real-tree check confirms all 45 apps call `help::wants_help(`.
- `boot_and_exit_status` by hand on both arches against the unchanged kernels from `7da0e54`: x86_64 `1 passed` (21.55s); x86_32 `1 passed` (21.35s). The strengthened sweep passes.

The fix touches `xtask/`, so the `verify` verdict above is stale for merge purposes; a fresh full verify runs on the review-fix head and its verdict lands in the next commit.

Verdict for the review-fix head `1551e89`:

- First run `FAIL verify exit=101 head=1551e89d19b6 seconds=203` — the pre-existing `slices_are_first_class_devices_on_a_partitioned_disk` case hit its 60s boot timeout with a completely silent guest (empty capture and empty stderr tails, log kept); this is tally occurrence 4 in `docs/todo/vfs-hdd-flow-silent-vm-on-shared-runner.md`. The by-target rerun passed (`PASS verify-rerun-partitioned_hdd_flow-x86_64 exit=0 head=1551e89d19b6 seconds=9`).
- The full rerun is the merge verdict: `PASS verify-rerun exit=0 head=1551e89d19b6 seconds=479` — the gate, both arches' full integration and the boot test on a clean tree.

## Review round 2

Two comments on PR #235 (review of `f6e6a37`), no code change needed:

1. **Required** (PR body): the Commits table lacked `f6e6a37`. Fixed in the body: the row is added, and the tally commit below joins it.
2. **Question**: the hard-disk boot timeout hit three runs on this branch; does the larger ROM lengthen the first boot? The tally, appended to `docs/todo/vfs-hdd-flow-silent-vm-on-shared-runner.md` as that file asks, and the answer: **no** — at this head with the larger ROM, boot-to-prompt medians are 1.57s x86_64 and 1.47s x86_32 (`boot_to_prompt_distribution`, 8 samples per arch, kernels from the merge verdict at `1551e89`), about 1/40 of the 60s timeout, and every occurrence recovered on rerun; the surviving failure logs all show a completely silent guest (empty capture and empty stderr tails), which a +69 KiB `INITRD.BIN` cannot produce — the family is the catalogued silent-VM one, not ROM size.

Tally of the silent-VM / 60s-timeout family (full detail in the todo file):

1. 2026-12-07, CI shared runner x86_64, PR #212 head `4171a6e`, `vfs_hdd_flow`, both tails empty — the occurrence that created the todo; rerun passed.
2. 2026-12-19, local verify x86_64, head `7da0e54`, `vfs_hdd_flow` — by-target rerun passed (13s); the log was superseded by the rerun, guest-output state not recorded.
3. 2026-12-19, CI x86_64 (run 50524187679, job 155895967626), head `854cbc9`, `vfs_hdd_flow` (`register_format_and_carve_directories_on_the_hard_disk_volume`), timeout after mark 3532, both tails empty; reported red in review round 1, CI green at `f6e6a37`.
4. 2026-12-19, local verify x86_64, head `1551e89`, `partitioned_hdd_flow` (`slices_are_first_class_devices_on_a_partitioned_disk`), timeout after mark 3731, both tails empty (log kept: `target/suite-logs/verify.log`); by-target rerun passed (9s).

## Review round 3

Review of `cfa7cfb`: no required findings. One note — this log and the PR body called the `7da0e54` and `1551e89` failures "slow boot", disagreeing with the tally (occurrence 4 silent guest, occurrence 2 not recorded). Wording fixed in both places to match the tally: the two failure entries above, the two friction lines, and the Verification section of the PR body.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M1 | check-style rejected the missing final newline in the freshly written exiter/main.rs and help.rs | ENV-TRAP | one gate cycle
M1 | first m1-check failed on E0308: usrlib::args() returns Vec, wants_help takes a slice | UNGUARDED | one gate cycle
M6 | the first x86_64 suite run failed on the new ps comparison: ps lists itself, so its own PID differed between snapshots | TASK | one suite cycle (~70s to the failure)
V | the first full verify failed on the pre-existing vfs_hdd_flow case (60s prompt timeout; guest-output state not recorded); the by-target rerun passed in 13s and the full verify rerun passed | TASK | one full verify cycle (~500s) plus a 13s rerun
Review-round-1 | the full verify on 1551e89 failed on the pre-existing partitioned_hdd_flow case (silent guest, 60s "rose>" timeout); the by-target rerun passed in 9s and the full verify rerun passed | TASK | one full verify cycle (~200s to the failure) plus a 9s rerun
