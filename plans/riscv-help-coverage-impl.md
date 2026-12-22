# CLI help on riscv64 — implementation evidence log

Parent document: `plans/riscv-help-coverage.md`. Base: `main@32f3a7f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The branch was rebased onto `origin/main` (`1f6812f`) before any milestone: the plan's precondition — PR #232 merged — became true after the plan commit was written, and every plan target (`apps/uartd`, `apps/mmio`, `RISCV64_APPS`) exists only on that merged port. The rebase kept the single plan commit (`ebd0d85`); the PR branch was pushed with `--force-with-lease`.
- `docs-for.sh` flags the `system/` path with the ABI/wire approval trigger. Checked against the real change: M0 adds a `pub const` name list to `system::boot_disk` — no ABI, no wire, no layout change, matching the plan's "What does not change". The plan states this, but carries no explicit maintainer approval text; review round 1 corrected this line and recorded the reviewer's reading and the rationale for the maintainer to confirm (see Review round 1).
- Plan amendment (2026-12-21, maintainer request before close): goal D / milestone M3 — `init`'s help must print every primitive the config grammar accepts, each with a behavior description and an example. Design decision recorded in the plan's Design D: fill `SPEC.commands` and `SPEC.examples` under the existing `usrlib::help` contract; extending `Command` with an example slot is rejected (it would touch eight other apps and the cli-help Detail to serve one app whose "commands" are config-file lines). Per-primitive examples live in the overview's `examples:` section; `init help <verb>` renders the verb's description plus usage.
- The plan's "No `docs/todo/` file" statement covered the plan's own scope. Two gaps noticed during execution — the `by-hand-env.sh` riscv64 gap (M1) and the `quiet-host.sh` gawk bug (M2) — became `docs/todo/` files anyway, per the standing rule that noticed-but-out-of-scope work becomes a todo file with a trigger. Review round 1 flagged the deviation as unrecorded; it is recorded here and in the PR body. The files stay — the review raised no objection to them.

## Milestones

### M0 — pin the roster at its new home

Edits:

- `system/src/boot_disk.rs`: `RISCV64_APPS: [&str; 32]` added beside `APP_DIRECTORIES`, byte-identical content moved from `xtask/src/arch.rs`; three unit tests in the module's existing model — 32 entries with unique names, every name resolves through `directory_of`, `uartd` and `mmio` present.
- `xtask/src/arch.rs`: local const deleted; `spec_of` reads `system::boot_disk::RISCV64_APPS` (xtask already depends on `system`, and three of its modules already use `system::boot_disk`).
- `docs/architecture/boot-media-and-harness.md`: the per-arch roster sentence names each const's real home (`BOOTSTRAP_APPS` in `xtask/src/arch.rs`, `RISCV64_APPS` in `system::boot_disk` beside `APP_DIRECTORIES`) — the old text named only `xtask/src/arch.rs`, which the move makes false.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → PASS, exit=0, head `ebd0d85` (tree carried the uncommitted milestone edits, as a pre-commit gate must), 55 s; log `target/suite-logs/m0-check.log`. The three new tests ran and passed: `boot_disk::tests::riscv64_roster_carries_thirty_two_unique_apps`, `boot_disk::tests::riscv64_roster_resolves_every_name_in_the_directory_table`, `boot_disk::tests::riscv64_roster_carries_uartd_and_mmio`. What it proves: the move is pure — the same 32 names now live in `system` and every one still resolves in the directory table, while `check` green carries the x86 unit surfaces and the check-arch dependency arrows, so neither the ROM build path nor the x86 sweep changed behaviour.

The first run of the gate failed E0277 in the new uniqueness test (`&str` compared with `str` inside the filter closure); fixed by comparing `&str` with `&str` and rerunning green. No size or behaviour claim changes: an unreferenced const emits no bytes, and no target's codegen changes.

Commit: `59044b5`.

### M1 — uartd's summary matches the driver-daemon pattern

Edits:

- `apps/uartd/src/main.rs`: the one `summary:` line is now `the UART input driver, source UART; client: inputd; started by init, do not run by hand` — mirroring `ps2d` field for field (role; source; client; lifecycle). The old `service UART` was wrong: uartd *binds* a source (`wire::SOURCE_NAME_UART`); the service is `inputd` (`wire::SERVICE_NAME`). No doc or test quotes the old text (checked by grep), so no document changes with this commit.

Gates:

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → PASS, exit=0, head `a0ce8a8` (tree carried the edit), 25 s; log `target/suite-logs/m1-check.log`.
2. ROM delta, measured with two `cargo xtask build riscv64` runs: baseline ROM (old summary) `target/rosx-riscv64-user/rom.img` = 2343828 bytes; with the new summary = 2343844 bytes → **+16 bytes**, inside the plan's "a few dozen bytes" expectation.
3. `bash .claude/skills/xtask-verify/scripts/suite.sh m1-rom-release env ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<repo>/target/rosx-riscv64/release/riscv64 cargo test -p tests-integration --test rom_release -- --test-threads=1` → PASS, exit=0, head `a0ce8a8`, 2 s; log `target/suite-logs/m1-rom-release.log`. The test reports `free 255801 KiB, released 2288 KiB`: the riscv64 pin of 255650 KiB holds with **151 KiB margin** — the plan expected ~150 KiB — so no re-pin. The plan's Unverified claim is settled at M1: the delta is 16 bytes and the pin stands.

Flake note: one exploratory run of this test with `--nocapture` failed once at the 60 s `OP_BUDGET` needle timeout (the panic carried a monitor `info registers` snapshot); four reruns — including the identical command shape — passed in ≤0.74 s. Per the xtask-verify rule only a second failure is real; treated as a load-sensitive flake and recorded in the friction log. A by-hand boot of the same QEMU command reaches `rose>` in 0.54 s on this host, so the 0.6 s test pass is real, not a vacuous run.

Commit: `acf6dd1`.

### M2 — the help sweep runs on riscv64

Edits:

- `tests-integration/tests/boot_and_exit_status.rs`:
  - `requires_full_app_set` now returns true for `disk_root()` **or** the riscv64 arch; the skip message for a future platform with neither root shape stays verbatim.
  - New `help_sweep_roster()`: a disk root sweeps `APP_DIRECTORIES` (the unchanged 47-app sweep, same order); otherwise every `RISCV64_APPS` name resolves through `directory_of` for its invocation path — `/srv/<name>` for the Srv daemons (`uartd`, `inputd`, `vfsd` on riscv), bare name for the rest (the shell's `SEARCH_PATH` finds them on the unpacked ramfs root, and `unpack.recipe` places every roster app at its table directory).
  - The sweep loop iterates the roster; the needles (`usage: <app>`, `<app> - `, prompt return) and the `ps` daemon-PID invariance assertion are unchanged — `daemon_pids` classifies by the table, which works per platform.
- `docs/architecture/cli-help.md`: the first invariant bullet states the per-platform rule the sweep enforces, and the Detail gate line now names the roster per platform — the old "every app in a real boot" text is false for riscv64, so it changes in the same commit.

Gates (all through `xtask-verify`, verdicts in `target/suite-logs/`):

1. `m2-check` — `cargo xtask check`: PASS, exit=0, head `9c9d8f0` (tree carried the edits), 25 s.
2. `m2-riscv-sweep` — `boot_and_exit_status` on riscv64 against the prebuilt release kernel: PASS, exit=0, 3 s. A `--nocapture` run proves the sweep executed: the only skip line is the NE2K case (riscv has no NE2K service step, by design) — the help-sweep guard did not skip, so all 32 roster apps answered `help` under test for the first time, with the PID invariance check.
3. `m2-test-riscv64` — full `ROSX_ARCH=riscv64 cargo xtask test`: PASS, exit=0, head `9c9d8f0`, 101 s; boot-test 26 checkpoints, 0 failures.
4. `m2-test-x86_64` — first full run FAILED on `partitioned_hdd_flow::slices_are_first_class_devices_on_a_partitioned_disk` (60 s `rose>` timeout, kernel idle in HLT, empty capture — the catalogued Med-flakiness row, slow first boot after the kernel rebuild). `rerun-failed.sh` passed the one target in 10 s against the same kernel; `m2-test-x86_64-r2` full suite PASS, exit=0, 255 s; boot-test 26 checkpoints, 0 failures. The x86 sweep case ran on the unchanged 47-app path.
5. `m2-test-x86_32` — full `ROSX_ARCH=x86_32 cargo xtask test`: PASS, exit=0, head `9c9d8f0`, 259 s; boot-test 26 checkpoints, 0 failures; the sweep case ran on the unchanged 47-app path.

What it proves: the riscv ROM's help claim is now pinned by a riscv run — 32 `help` invocations plus the daemon-PID invariance check execute on the platform where those apps ship — while the x86 suites prove the 47-app sweep is byte-for-byte the behaviour it was.

Commit: `3ea2be8`.

### M3 — init's help documents the config grammar (amendment)

Amendment of 2026-12-21 (maintainer request before close): `init`'s help must print every primitive the config grammar accepts, each with a behavior description and an example.

Edits:

- `apps/init/src/main.rs`: `SPEC` fills `commands` with one `Command` per grammar primitive — `service <program> <probe>`, `run <program> [args...]`, `handoff <program> [args...]`, `conf <rom:<name>|/path>`, `mkdir <path>`, `copy rom:<name> <path>` — each with a one-line behavior description of what `run_one_step` actually does; `examples` carries one real shipped config line per primitive (`service rom:vfsd VFS`, `run rom:mount ram /`, `handoff rom:shell`, `conf rom:unpack.recipe`, `mkdir /bin`, `copy rom:shell /bin/shell` — the riscv64 `init.cfg` and the generated `unpack.recipe`). The existing `usrlib::help` contract carries this as-is; no `Command` change, so no other app moves.
- `tests-integration/tests/boot_and_exit_status.rs`: new case `init_help_documents_the_plan_grammar` — runs `init help` and pins all six `  <verb> - ` command lines (the renderer emits the dash only for a non-empty summary) plus each example line verbatim. No platform guard: `init` is in `APP_DIRECTORIES` and `RISCV64_APPS` alike, so every port's root carries it.
- `docs/architecture/boot-plan.md`: one sentence in the Grammar paragraph — `init help` prints the grammar, pinned by the new case.
- `plans/riscv-help-coverage.md`: the amendment itself — goal D, Design D, milestone M3, header amendment line.

Red first: the case ran against the unchanged code and failed exactly at the first verb needle — `timed out after 10s waiting for output containing "  service - "` (`/home/ghisi/tmp/opencode/m3-red-riscv64.log`); every earlier case in the group, including the help sweep, passed.

Gates:

1. riscv64 after the SPEC change: `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs> cargo test -p tests-integration --test boot_and_exit_status -- --test-threads=1` PASS (`m3-green-riscv64.log`).
2. x86_64 after `cargo xtask build`: the same file PASS, 22 s (`m3-green-x86_64.log`).
3. `rom_release` riscv64: `free 255801 KiB, released 2292 KiB` — the 255650 KiB pin holds with the margin unchanged at 151 KiB, no re-pin (released grew 2288 → 2292 KiB with init's strings).
4. `cargo xtask check` green in the pre-commit hook. Commit: `fb64925`.

Amended merge evidence: `suite.sh verify-m3 cargo xtask verify` (head `fb64925`) FAILED on `partitioned_hdd_flow::slices_are_first_class_devices_on_a_partitioned_disk` — the catalogued Med row for the third time, same signature (60 s `rose>` needle, kernel `HLT=1`, empty capture); the one-target rerun passed in 9 s against the same kernel. A full-suite rerun (`verify-m3-r2`) was killed by this session's own 600 s background timeout and overlapped another agent session's xtask/QEMU run on the host, so it carries no verdict (INCOMPLETE). `suite.sh verify-m3-r3 cargo xtask verify` — **PASS**, exit=0, head `fb6492592b51`, 562 s, clean (no STALE-HEAD, no DIRTY-TREE): the gate, the builds, the integration suites on all three arches and the boot-test all green, with the new case among them. The commit that records this verdict here is docs-only and follows it; the PR body points at it as the amended merge evidence.

What it proves: `init help` lists every primitive the grammar accepts with its behavior and a real example — on both root shapes, in a real boot, pinned by the same sweep family that pins the roster help.

## V — merge evidence

`bash .claude/skills/xtask-verify/scripts/suite.sh verify-final cargo xtask verify` → **PASS**, exit=0, head `532df49792c6`, 557 s; log `target/suite-logs/verify-final.log`: the gate, the builds, the integration suites on x86_64, x86_32 **and riscv64**, and the boot-test (26 checkpoints, 0 failures, 0 skipped) all green — `boot_and_exit_status` (the help sweep) ran on all three arches. The verdict is clean: no STALE-HEAD, no DIRTY-TREE. It is the merge evidence.

Superseded by the amendment: the plan's final head moved with M3, and the amended merge evidence is `verify-m3-r3` (PASS, head `fb64925`) — see M3.

Run history: the first `verify` (head `3ea2be8`) FAILED on `blockd_refresh_witness::a_refresh_after_a_vendor_face_table_edit_recurates_the_namespace` — a catalogued Low-Med row, 60 s timeout with the kernel idle in HLT and an empty capture; the one-target rerun passed in 3 s against the same kernel. `verify-r2` (same head) PASSed in 555 s but carried DIRTY-TREE (this log's friction line was uncommitted at the time), so it is not merge evidence; the docs-only commit `532df49` cleaned the tree and `verify-final` produced the clean verdict above. The verdict belongs to head `532df49`; the commit that records it here is docs-only and follows it.

## Review round 1

Review by rghisi (COMMENTED, on head `e73d729`): "No required findings. Two notes and one question", plus one note outside the diff. Each item and its handling:

- **Note — the `system/` approval wording.** The reviewer judged the const list outside the stop-and-ask rule (names only, no layout) but found the impl log claiming an approval the plan does not contain. Fixed: the `Decisions taken` line above now states the facts. The rationale for the roster in `system`, recorded for the maintainer to confirm: `APP_DIRECTORIES` — the same class of name list, consumed the same way (xtask packs the ROM from it, the tests sweep it, `unpack.recipe` places apps by it) — already sits in `system::boot_disk`, and the plan's design rejected the two alternatives (hardcoding the list in the test would drift from the ROM silently; making `tests-integration` depend on `xtask` would make the tool a library). No code change.
- **Note — the plan says "No `docs/todo/` file" and the PR adds two.** A real deviation, unrecorded at the time. Fixed: recorded in `Decisions taken` above and in the PR body's "Where reality differed from the plan". The todo files stay.
- **Note outside the diff — the skip message names only the directory table.** After M2 the message is true only for a disk root. The reviewer offered to name both rosters or leave the text; chosen: change it. The message now reads `it sweeps the platform's app roster (the directory table on a disk root, RISCV64_APPS on riscv64), and this platform has neither root shape` — matching the per-platform rule `cli-help.md` states. No test pins the old text (grep-checked), and no registered platform ever prints it: it prints only on a platform with neither root shape.
- **Question — does the maintainer accept a per-port policy list in `system`?** Directed at the maintainer; the rationale above is recorded in the PR body for the confirmation. No further action this round.

Gate for this round: the round changes one string in a path no registered platform prints, so no suite result can change — but the verdict belongs to the head it ran on, so `cargo xtask verify` reruns on the review head for a clean verdict.

Review-round verdict: `bash .claude/skills/xtask-verify/scripts/suite.sh verify-r3 cargo xtask verify` — PASS verify-r3 exit=0 head=491550ae1da1 seconds=557, clean (no STALE-HEAD, no DIRTY-TREE); the gate, all three arches' integration suites and the boot-test (26 checkpoints, 0 failures, 0 skipped) all green. The commit that records this verdict here is docs-only and follows the verdict; the PR body points at it as the review-round merge evidence.

## Review round 2

Review by rghisi (COMMENTED, on head `5569c63`): "1 required finding", and round 1's items all confirmed handled at head `5569c63`.

- **Required — the PR body's `Commits` table lists ten commits; the PR has eleven.** The table was refreshed before the friction-line commit `5569c63` was pushed, so the head commit went unlisted. Fixed: the body gained the `5569c63` row, then this round's own recording commit (docs-only) and its row — `check-body.sh` checks the table against `origin/main..HEAD`, so the refresh that adds this commit's row is the last body change and the table then matches the branch head. No code change, so no re-run of the suites: the verdict's head `491550a` is unchanged, and the reviewer verified `fe8d1a4` and `5569c63` are impl-log-only.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first gate run (m0-check) failed E0277 in the new boot_disk uniqueness test: &str compared with str inside the filter closure; the compiler caught it first-run, fixed and rerun green | TASK | one extra gate run, ~2 min
takeover | resume.sh checked out a branch whose base (32f3a7f) predates the plan precondition (#232 merged as ca6f913), so the plan targets were not in the tree; rebased onto origin/main and force-pushed before M0 | TASK | one rebase, ~2 min
M1 | first --nocapture run of the riscv64 rom_release test failed at the 60 s OP_BUDGET needle timeout (panic carried a monitor info-registers snapshot); four reruns including the identical command shape passed in <=0.74 s, and a by-hand boot reaches rose> in 0.54 s — load-sensitive flake, no second failure | ENV-TRAP | one rerun round plus investigation, ~10 min
M2 | suite.sh's quiet-host check prints an awk error on every run (gawk rejects -v load as a variable name) and silently treats the load check as 'not busy'; verdicts unaffected on a quiet host | ENV-TRAP | negligible; a docs/todo records the fix
M2 | first full x86_64 cargo xtask test failed on partitioned_hdd_flow (60 s 'rose>' timeout with the kernel idle in HLT — a catalogued Med-flakiness row); rerun-failed passed in 10 s against the same kernel and the full-suite rerun was green | ENV-TRAP | two reruns, ~5 min
V | first cargo xtask verify failed on blockd_refresh_witness (60 s timeout, kernel idle in HLT, empty capture — Low-Med catalogued row); the one-target rerun passed in 3 s against the same kernel; full verify rerun in progress | ENV-TRAP | one rerun round, ~15 min
review-1 | review round 1 flagged two unrecorded deviations (impl log claimed an approval the plan does not carry; two docs/todo files against the plan's 'No docs/todo/ file' line) and a stale skip message the M2 generalization left naming only the directory table | PLAN-DEFECT | one review-fix commit plus a full verify re-run, ~15 min
review-2 | PR body's Commits table was refreshed before the friction-line commit was pushed, so the body omitted the head commit 5569c63; the reviewer caught it as the round's one required finding | TASK | one body refresh round, ~5 min
M3 | verify-m3 FAILED on partitioned_hdd_flow (the catalogued Med row's third occurrence — 60 s rose> needle, kernel HLT=1, empty capture); the one-target rerun passed in 9 s against the same kernel and verify-m3-r3 was clean | ENV-TRAP | one rerun round plus a full verify rerun, ~20 min
M3 | verify-m3-r2 was killed by this session's 600 s background-command timeout (a full verify needs a little over 10 min on this host) and ran concurrently with another agent session's xtask/QEMU suites on the same host; r3 ran without a kill-timeout behind the quiet-host drain gate | ENV-TRAP | one INCOMPLETE run plus a third verify, ~15 min
M3 | git push failed twice with 'Temporary failure in name resolution' while direct TCP to GitHub worked; resolvectl query then resolved slowly (~11 s) and the push succeeded — no artifact changed | ENV-TRAP | two failed pushes plus resolver diagnosis, ~5 min
