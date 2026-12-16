# Init conf second stage — init runs `/init.cfg` from the mounted volume

> **Status:** executed (2026-12-15). Written against `main@26fb02e`; every milestone carries its commit and gate in the impl log, and a maintainer-directed follow-up round runs the conf cases on both arches.
> **Amended (2026-12-15, after M0, maintainer approved):** the conf file name is `/init.cfg`, not `/init.conf`. The extension `conf` is 4 bytes, past the FAT 8.3 cap of 3: the engine refuses to create the name and an mtools-staged copy hides behind an LFN entry the engine skips. M0 settled this negatively; the impl log holds the evidence. Forward-looking mentions below carry the new name; the `Today` section keeps the original question as history.
> **Origin:** the maintainer wants to add boot commands after the fact without rebuilding the kernel: the ROM-bootstrapped plan stays, and a file on the filesystem carries further steps. The plan's argv transport is capped at 15 steps and 512 bytes, which is the other pressure.
> **Evidence base:** `apps/init/src/main.rs`, `system/src/boot_plan.rs`, `arch/x86_64/src/main.rs` and `arch/x86_32/src/main.rs` (the plans), `protocol/vfs/src/client.rs` (`stat`, `read_whole`), `tests-integration/tests/disk_boot.rs` and `tests-integration/src/fat_disk.rs` (the disk harness), `docs/architecture/boot-plan.md`, `docs/architecture/boot-media-and-harness.md`, `docs/todo/init-program-name-as-a-kernel-parameter.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. Add a plan verb `conf <path>`: init reads the file at `<path>` from the mounted volume and runs its lines as further steps, using the same grammar as the plan.
B. A conf file may itself contain `conf` lines. Nesting is plain recursion and has no guard (`docs/decisions/init-conf-nesting-has-no-loop-guard.md`).
C. Rename the verb `exec` to `handoff` everywhere (`system`, init, both arch plans, docs, the one test that names it). The behaviour is unchanged: the program is loaded, init ends. A `handoff` inside a conf file ends init like one in the plan.

Both ports add `conf /init.cfg` right after `run rom:mount ata0d0p0 /`. Not changed: `protocol/*`, the kernel ABI, `unsafe` counts, the 486 floor. The `system::boot_plan` grammar changes (a new verb, a renamed verb); the maintainer approved both.

## Today

- `arch/*/src/main.rs` builds `BootPlan` (11 steps today) and passes `encode()` as init's argv. The builder asserts at most 15 steps and 512 bytes (`system/src/boot_plan.rs`: `MAX_PLAN_STEPS`, `MAX_PLAN_BYTES`).
- `apps/init/src/main.rs::run_plan` loops over `usrlib::args()[1..]`, calls `parse_step`, and dispatches `Service`, `Run`, `Exec`. A successful `Exec` returns from `run_plan` and init ends; a failed one falls through. Log-and-continue.
- `read_from_vfs` already connects the typed `Vfs` client and calls `read_whole(path)`. `read_whole` stats the entity and reads `size` bytes; it has no cap of its own. `Vfs::stat` and `Vfs::open` are public.
- The only test naming the verb's logs is `tests-integration/tests/disk_boot.rs` (`[INIT] handing over to …`, `[INIT] hand-off … unavailable`). Those log texts do not change.
- Verb name sites (`grep -rnE "VERB_EXEC|Step::Exec|\.exec\(|\bexec (rom:|/bin)|hand_off"`): `apps/init` 3, `arch/x86_32` 2, `arch/x86_64` 2, `system/src/boot_plan.rs` 13, `tests-integration/tests/disk_boot.rs` 3, `docs/architecture/boot-plan.md` 2, `docs/architecture/boot-media-and-harness.md` 1.
- **Unverified:** that the plan with one more step stays within 512 bytes. Settled at M0 by encoding today's plan and measuring.
- **Unverified:** that `ted` or the shell can create `/init.conf` on the mounted FAT volume under the name `init.conf` (8.3 / long-name behaviour of the FAT engine). Settled at M0.
- **Unverified:** whether `create_bootable` and `write_seed` work for the x86_64 harness as for x86_32 (`disk_boot.rs` skips x86_64). Settled at M0; the integration case in M3 runs on every arch that the harness supports and skips like `disk_boot.rs` otherwise.

## Design

**Grammar** (`system::boot_plan`, numbers and layouts only):
- `VERB_CONF = "conf"`, `Step::Conf { path }`, `BootPlan::conf(path)`. The path token goes through `parse_program`'s `Vfs` rule: it starts with `/` and names something; any other form is `PlanError::Malformed` (and panics the builder at add time like every bad token).
- `VERB_EXEC`/`Step::Exec`/`BootPlan::exec` become `VERB_HANDOFF`/`Step::Handoff`/`BootPlan::handoff`, token `handoff`. There is no `exec` alias: both ports and the one test change in the same commit, and an unknown verb already decodes as `UnknownVerb`.
- `MAX_CONF_BYTES = 4096`: a conf file larger than this is refused whole.
- `conf_lines(text) -> impl Iterator<Item = (usize, &str)>`: pure; yields `(line number from 1, trimmed line)` for every line that is not blank and does not start with `#`. Trimming removes leading/trailing whitespace including `\r`. Interior repeated spaces are not collapsed: `parse_step` reports such a line `Malformed`.

**Init** (`apps/init/src/main.rs`, principle: the user edge decodes wire to user view):
- `run_plan` becomes a thin caller of `run_steps(rom, lines) -> bool`, where `bool` means "a handoff succeeded, stop". `run_steps` is the old loop; a `Conf` step calls `run_conf(rom, path)`, and a `true` from it propagates straight up through every nesting level.
- `run_conf(rom, path) -> bool`: connect `Vfs`, `stat(path)`; a stat error logs `[INIT] <path> not available` and returns `false`; a size above `MAX_CONF_BYTES` logs `[INIT] <path> too large` and returns `false`; otherwise `read_whole`, check UTF-8 (a failure logs `[INIT] <path> is not text`), then `run_steps` over `conf_lines`, logging `[INIT] <path>:LINE malformed step …` with the file line number. Disconnect before running the steps, so nested `conf` steps open their own connection and a `run` step is not holding one.
- ROM tokens (`rom:<name>`) work in conf files; init keeps the one `RomImage` for the whole run.
- Log-and-continue everywhere: a missing, oversized, non-UTF-8 or unreadable file never stops the plan. No loop guard (decision record).
- The kernel stays out of it: init reads the file through the VFS like any program image. No new syscall, no new `unsafe`.

**Plan placement** (both ports identical, `arch/*/src/main.rs`): `.run("rom:mount", &["ata0d0p0", "/"])`, then `.conf("/init.cfg")`, then the `/srv/pcid`, `/srv/ne2kd` services and the `handoff` pair. A conf file can therefore start services before the shell. The plan gains one step (12 of 15).

**Invariants kept** (`docs/architecture/boot-plan.md`): both ports boot the same plan; every program token names its source; failure policy is log-and-continue; plans stay inside the argv transport. The doc's invariant list grows by "a conf file is plan grammar read from the mounted volume, at most 4 KiB, nesting unguarded".

## Milestones

### M0 — pin the behaviour
Characterisation on the unchanged code; no production change.
- Unit test in `system/src/boot_plan.rs`'s `#[cfg(test)]` module: today's shipped plan shape (the 11 steps built with the real builder calls, copied from the arch mains) encodes within `MAX_PLAN_BYTES`, and the remaining slack is recorded in the impl file. This settles the 512-byte **Unverified**.
- Settle the FAT-name and x86_64-harness **Unverified:** claims with `cargo xtask run` / the harness by hand (`qemu-integration-debugging` skill); record the answers in the impl file.
- Confirm `cargo test -p tests-integration --test disk_boot` passes on x86_32 with the strings the plan keeps.
Gate: `cargo xtask check` green; `cargo test -p system boot_plan` green; `ROSX_ARCH=x86_32 cargo xtask test` selected `disk_boot` cases pass.

### M1 — rename `exec` to `handoff`
`system/src/boot_plan.rs` (constant, `Step` variant, builder method, parser arm, tests), `apps/init/src/main.rs`, both arch mains, `tests-integration/tests/disk_boot.rs` if it names the verb, `docs/architecture/boot-plan.md`, `docs/architecture/boot-media-and-harness.md`. No behaviour change; log texts unchanged. Plans under `plans/` keep the old word (history).
Gate: `grep -rnE "VERB_EXEC|Step::Exec|\.exec\(|\bexec (rom:|/bin)" --include=*.rs --include=*.md . | grep -v '^./plans/'` prints nothing; `cargo xtask check` green; `cargo xtask test` on both arches: the `disk_boot` cases pass.

### M2 — the `conf` verb, the conf parser and init's recursion
`system/src/boot_plan.rs`: `VERB_CONF`, `Step::Conf`, the `parse_step` arm, `MAX_CONF_BYTES`, `conf_lines`. `apps/init/src/main.rs`: `run_steps`, `run_conf`, the logs above (the first non-test callers of the new items). `BootPlan::conf` waits for M3, which gives it its caller in the arch plans. Unit tests in `system`: `parse_step` accepts `conf /init.cfg` and reports `Malformed` for a path without a leading `/`, for a bare `/` and for extra tokens; `conf_lines` skips blank and `#` lines, trims `\r`, numbers lines from 1 across skipped lines and keeps a last line without a newline; `service`, `run`, `handoff` and `conf` lines from a conf text each parse with `parse_step`. No shipped plan has a `conf` step yet, so behaviour on disk is unchanged.
Gate: `cargo test -p system boot_plan`; `cargo xtask check`; `cargo xtask test` on x86_32: the `disk_boot` cases pass unchanged.

### M3 — both ports add the step, and the integration cases
`BootPlan::conf` (with its builder round-trip unit test) and `.conf("/init.cfg")` after the mount step in `arch/x86_64/src/main.rs` and `arch/x86_32/src/main.rs`. New cases in `tests-integration/tests/disk_boot.rs` (same skip rules and disk staging as the existing ones):
1. Stage `/init.cfg` with a comment, a blank line, `run /bin/mkdir /fromconf` and `conf /more.cfg`, and `/more.cfg` with `run /bin/mkdir /nested`; boot; expect `[INIT] running /bin/mkdir` twice before `[INIT] handing over to /bin/shell`, and `ls` listing both directories. (The M3 run found `/from-conf` unrepresentable too — the engine's 8.3 fold refuses `-` — so the fixture follows the approved 8.3 naming.)
2. A disk with no `/init.cfg` logs `[INIT] /init.cfg not available` and still reaches the shell.
3. A conf `handoff /bin/shell` ends init before the plan's own handoff (exactly one `handing over`).
4. A conf larger than `MAX_CONF_BYTES` logs `[INIT] /init.cfg too large` and the plan continues.
No loop case: nesting is unguarded by decision.
Gate: `cargo xtask check`; `cargo xtask test` on x86_32 and x86_64: the new `disk_boot` cases pass (`xtask-verify` skill; the verdict comes from the log files); `[IRQGUARD]` stays silent.

### M4 — docs
`docs/architecture/boot-plan.md`: the `conf` verb, the `handoff` rename, placement, the conf-file rules (grammar, 4 KiB cap, log-and-continue, nesting unguarded with a pointer to the decision record), the plan's new step count. `docs/architecture/boot-media-and-harness.md`: the plan sentence. Run `design-review` before committing.
Gate: `cargo xtask check`; `grep -rn "exec" docs/architecture/boot-plan.md docs/architecture/boot-media-and-harness.md` shows no verb use.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head, with the `retro` step-end report.

## Out of scope

- A default `/init.cfg` on the shipped disk (the file is optional; `docs/todo/` file not created: no trigger yet).
- Variables, conditionals, quoting or arguments with spaces in conf lines, and collapsing repeated spaces.
- Re-reading the file after boot, or a shell command that re-runs it.
- A loop guard: `docs/decisions/init-conf-nesting-has-no-loop-guard.md`.
