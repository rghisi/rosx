# Init config in the ROM — the boot plan becomes a file each arch port ships

> **Status:** planned (2026-12-20). Written against `main@ca6f913` (after the riscv64 port, #232). Nothing in this plan is built yet.
> **Origin:** the maintainer wants the bootstrap sequence out of the arch `main.rs` files and out of `system`: every port (x86_64, x86_32 and riscv64) owns an `init.cfg` in its `src/` folder, the image build copies it into the ROM, and the kernel starts `init` with that file as its only argument.
> **Evidence base:** `arch/x86/x86_64/src/main.rs`, `arch/x86/x86_32/src/main.rs` and `arch/riscv/riscv64/src/main.rs` (the `BootPlan` blocks), `xtask/src/arch.rs` (`BOOTSTRAP_APPS`, `RISCV64_APPS`), `docs/architecture/riscv64-virt.md`, `apps/init/src/main.rs`, `system/src/boot_plan.rs`, `system/src/args.rs`, `xtask/src/main.rs` (`collect_rom_files`, `pack_rom`, the recipe test), `xtask/src/rom_recipe.rs`, `xtask/src/arch.rs`, `tests-integration/tests/disk_boot.rs`, `tests-integration/src/fat_disk.rs`, `docs/architecture/boot-plan.md`, `docs/architecture/boot-media-and-harness.md`, `docs/decisions/init-conf-nesting-has-no-loop-guard.md`, `plans/init-conf-second-stage.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. Each arch port carries `<port dir>/src/init.cfg` — `arch/x86/x86_64/`, `arch/x86/x86_32/`, `arch/riscv/riscv64/` — the whole bootstrap sequence as plan-grammar text. `cargo xtask build` packs it into that platform's ROM as the entry `init.cfg`.
B. The kernel starts `init` with one argument, `rom:init.cfg`: `load_elf_program("init", init_elf, <argv: init, rom:init.cfg>, FutureOwner::Kernel)`. `init` runs that file through the `conf` machinery it already has. A bare `init` prints its help.
C. The plan grammar (`boot_plan.rs`: verbs, `parse_step`, `parse_program`, `conf_lines`, `MAX_CONF_BYTES`, `Program`, `Step`, `PlanError`) moves into `apps/init`. `BootPlan`, `INIT_ARGV0`, `MAX_PLAN_STEPS` and `MAX_PLAN_BYTES` are deleted. `system` holds nothing about `init`.

Not changed: the kernel ABI, `protocol/*`, `system::boot_disk` and `system::rom`, the disk `/init.cfg` second stage and its four integration cases, `unpack.recipe` and its generation, new `unsafe`, the 486 floor, the log texts that tests match. The removal of `boot_plan` from `system` is a `system` API change that the maintainer asked for.

## Today

- The two x86 ports build the same 12-step plan with `BootPlan` and pass `encode()` as init's argv (`x86_64/src/main.rs:80-94`, the same block in `x86_32`). riscv64 builds its own 7-step plan the same way (`riscv64/src/main.rs:81-90`): `service rom:vfsd`, `service rom:inputd`, `service rom:uartd` (probe `input_protocol::wire::SOURCE_NAME_UART`), `run rom:mount ram /`, `conf rom:unpack.recipe`, `handoff /bin/shell`, `handoff rom:shell`. It has no disk, PS/2 or NIC step, and its ROM roster is `RISCV64_APPS`, which carries the recipe. The argv transport caps it at 15 steps and 512 bytes (`system/src/args.rs`).
- `apps/init/src/main.rs::run_plan` runs `usrlib::args()[1..]` through `run_steps`. `Step::Conf` already dispatches on the token: `rom:<name>` goes to `run_rom_conf` (no size cap, the ROM is mapped), `/path` goes to `run_vfs_conf` (4 KiB cap).
- `system::boot_plan` has these users outside `system`: all three arch ports (builder), `apps/init` (grammar), `xtask/src/rom_recipe.rs` (`VERB_COPY`, `VERB_MKDIR`, and `parse_step`/`conf_lines`/`Step` in its tests), `xtask/src/main.rs:583-591` (a test that parses the packed recipe), `tests-integration/tests/disk_boot.rs:4` (`MAX_CONF_BYTES`).
- The x86 probe strings come from protocol-crate constants (`ata_protocol::wire::SERVICE_NAME`, `block_protocol::manager::wire::SERVICE_NAME`, `vfs_protocol::wire::SERVICE_NAME`, `input_protocol::wire::SERVICE_NAME` and `SOURCE_NAME_PS2KEYBOARD`, `pci_protocol::wire::SERVICE_NAME`; the NE2K probe is the literal `"NE2K"`); riscv64 adds `input_protocol::wire::SOURCE_NAME_UART`. **Unverified:** the exact string each constant holds. Settled at M0 by printing them.
- `pack_rom` builds the ROM from `spec.rom_apps` read out of the user release dir, plus `unpack.recipe` when the roster is larger than `BOOTSTRAP_APPS`. `ArchSpec.facts.kernel_manifest` is `arch/x86/<port>/Cargo.toml` or `arch/riscv/riscv64/Cargo.toml`, so the port's `src/` folder is derivable. **Unverified:** that every consumer of the ROM (`xtask build`, `tests-integration/src/fat_disk.rs`) goes through `collect_rom_files`/`pack_rom` and none packs its own list. Settled at M0 with `grep -rn "rom::encode" xtask tests-integration`.
- `tests-integration/tests/rom_release.rs` pins a free-KiB count per arch (x86_64 127848, x86_32 128134, riscv64 255650) with `FREE_SLACK_KIB` of slack. **Unverified:** that one more ROM entry of a few hundred bytes stays inside the slack on all three arches. Settled at M0 by arithmetic against `FREE_SLACK_KIB` and at M2 by the case itself; the pins are not edited unless the case fails, and an edit would be a new decision.
- **Unverified:** that a ROM entry named `init.cfg` round-trips through `system::rom::encode` and `usrlib::rom::find` (name limit 57 bytes, so it should). Settled at M0.

## Design

**Argv.** The ports pass the blob `b"init\0rom:init.cfg\0"` (argv0 `init`, one argument). Each port holds it as one `const` in its `main.rs`. No builder, no helper in `system`. **Open, default taken:** a shared kernel helper for the blob would not remove duplication that matters (one line per port) and is not added.

**Init** (`apps/init`, user edge decodes wire to user view):
- The grammar moves to `apps/init/src/plan.rs` (or `grammar.rs`), code moved unchanged apart from deletions, with its unit tests. `apps/init` is `no_std` and a PIE app, so the tests run where the crate's existing unit tests run; **Unverified:** that `apps/init` has a host unit-test path. Settled at M0 by `cargo test -p init` (compare `cargo test -p usrlib`). If it has none, the grammar's tests move to `tests-integration` boot cases and the plan records the gap; no `system` or new-crate fallback without asking, because the maintainer chose "init owns the parser alone".
  - **Settled at M0 and executed at M3:** `apps/init` has no host unit-test path (`cargo test -p init` runs zero tests), so the grammar's tests moved to `tests-integration` boot cases: the `disk_boot` malformed-lines case pins `conf_lines` numbering across comments and blank lines, the per-line rejection log and the log-and-continue policy; the four existing conf cases pin nesting, the conf hand-off, the missing file and the oversized refusal; the riscv64 boot unpacks `unpack.recipe` and proves the `mkdir`/`copy` lines parse in the real consumer. The gap: the remaining per-variant granularity of `parse_step`/`parse_program` (each individual `Malformed` rejection) has no automated coverage; `init` owns the parser alone and carries no host test path, so it stays uncovered until `init` gains one.
  - **Restored at the review round (2026-12-20):** the reviewer asked whether the grammar file could be included from a host test target; it can — `tests-integration/src/init_grammar.rs` includes `apps/init/src/plan.rs` via `#[path]` under `#[cfg(test)]` and ports the 18 grammar tests from the deleted `boot_plan.rs` suite verbatim (plus a pin of `MAX_CONF_BYTES` at 4096, mirroring `disk_boot`'s local const). They run inside `cargo xtask check`'s tests-integration stage. The builder/encode/cap tests died with the builder and stay dead; the per-variant `Malformed` gap above is closed.
- `run_plan` shrinks: read `args[1]`, a missing argument prints the help (required-argument rule), then `run_conf` on the token. A `rom:` token takes the ROM path, a `/path` token the volume path, as today. The step-count banner (`boot plan of N steps`) becomes `[INIT] boot config <token>`; **Unverified:** whether any test matches `boot plan of`. Settled at M0 with `grep -rn "boot plan of" tests-integration xtask`, and the log text stays identical if one does.
- `SPEC.usage` becomes `init <config>`; `help` keeps working. Failure policy is unchanged: log-and-continue, a failed `handoff` falls through.
- No step cap, no byte cap on the ROM config: it is a mapped ROM entry. The disk `/init.cfg` keeps `MAX_CONF_BYTES`.

**`init.cfg` per port** (`arch/x86/x86_64/src/init.cfg`, `arch/x86/x86_32/src/init.cfg`, `arch/riscv/riscv64/src/init.cfg`): each port's current plan as text — 12 steps on each x86 port, the 7 riscv64 steps above on riscv64, which stays disk-less and keeps `conf rom:unpack.recipe` — `#` comments allowed by the grammar. The comment rule of `cargo xtask check` applies to Rust sources; **Unverified:** that `check-style` does not scan `.cfg` files. Settled at M0 (`rg -n "\.cfg" xtask/src`). The probe strings are written as literals. **The writer of the file owns their correctness** (maintainer decision): no check pins them to the protocol constants. A probe typo shows up as `[INIT] <probe> not ready` after a ~10 s wait. The service-name mechanism is expected to change with PR #238 (class-based IPC names, `plans/ipc-service-classes.md`), which will touch these literals anyway. The plan records that in a `docs/decisions/` file (see below).

The two x86 files are identical today and the riscv64 file differs by design; all are separate files (per-port ownership). No equality assertion; drift is accepted.

**xtask** (no new dependency on `init`):
- `collect_rom_files` adds the entry `init.cfg`, read from `<kernel_manifest dir>/src/init.cfg`, for every platform. A missing file fails the build with a message naming the path.
- `rom_recipe.rs` holds its own `"mkdir"` / `"copy"` strings in place of `VERB_MKDIR`/`VERB_COPY`. Its tests and `main.rs:583-591` drop the `parse_step` checks and assert on the text (line shape: `mkdir /d`, `copy rom:<app> <dest>`); the real parse proof is `init` reading the recipe at boot.
- `disk_boot.rs` uses `4096` through a local const named for the rule it tests.

**Docs.** `docs/architecture/boot-plan.md` is rewritten around the file (invariants: the kernel starts `kstatsd` and `init <config>`; the config is plan grammar in the ROM; the grammar lives in `init`). `boot-media-and-harness.md`'s plan paragraph, the riscv64 wording in `docs/architecture/riscv64-virt.md` (**Unverified:** whether it names `BootPlan`; settled at M0 with `rg -n "BootPlan|boot_plan" docs`) and the `AGENTS.md` invariant lines (`Boot is plan-driven by system::boot_plan`) change to match. The boot-plan doc's sentence on the riscv64 plan is rewritten around its `init.cfg`. A new `docs/decisions/init-cfg-probes-are-not-checked.md` (`status: open`, `revisit-when: PR #238 changes the service names`) records decision 2.

**Principles.** Domain knowledge is owned by the subsystem that uses it: the boot grammar belongs to `init`, not to the shared treaty (`system` keeps numbers and layouts only). Dependency arrows: no crate gains an arrow to `init`; `system` loses a module. Run `design-review` before M2 and again before the last commit.

## Milestones

### M0 — pin the behaviour
Characterisation on the unchanged tree, settling every **Unverified:** claim above: print the protocol constants; `grep` for `rom::encode`, `boot plan of`, `\.cfg` in the style gate; `cargo test -p init`; a ROM round trip of an `init.cfg` entry; and record the boot log of all three ports (`[INIT]` lines in order) with `cargo xtask test` on the disk-boot and `rom_release` cases as the baseline.
Gate: `cargo xtask check` green; the impl log holds each answer and the baseline `[INIT]` sequence.

### M1 — ship `init.cfg` in the ROM
Add the three `init.cfg` files (each port's current steps), the `collect_rom_files` entry and its unit test (the roster-only ROM carries `init.cfg`, a missing file errors). Nothing reads the entry yet.
Gate: `cargo xtask check` green; `cargo xtask build x86_64`, `x86_32` and `riscv64` produce a ROM whose entry list contains `init.cfg` (list it through the ROM parser in the xtask test).

### M2 — switch the ports to `init <config>`
`init` takes `args[1]` as its config token and runs it; bare `init` prints help. All three `main.rs` files pass `b"init\0rom:init.cfg\0"` and drop the `BootPlan` import. The grammar still sits in `system` for now.
Gate: `cargo xtask check` green; the disk-boot, `rom_release` and conf cases pass on all three arches (`ROSX_ARCH=riscv64` included) and each arch's `[INIT]` sequence equals its M0 baseline.

### M3 — move the grammar out of `system`
Move `boot_plan.rs` into `apps/init`, delete the builder and limits, update `xtask` (`rom_recipe.rs`, `main.rs` test) and `disk_boot.rs` as in Design, and delete `pub mod boot_plan` from `system/src/lib.rs`. Update `xtask/arch-rules.txt` only if the dependency arrows change (they should not).
Gate: `cargo xtask check` green; `rg -n "boot_plan|BootPlan" system xtask arch tests-integration` prints no `system::boot_plan` use; the grammar unit tests run in `apps/init` (or the M0 fallback is recorded).

### M4 — docs and decision record
Rewrite `docs/architecture/boot-plan.md`, edit `boot-media-and-harness.md` and the `AGENTS.md` invariants, add `docs/decisions/init-cfg-probes-are-not-checked.md`, and update `docs/todo/init-program-name-as-a-kernel-parameter.md` if its text no longer applies.
Gate: `cargo xtask check` green; `bash .claude/skills/plan-feature/scripts/plan-lint.sh plans/init-cfg-in-rom.md` prints `plan ok`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, covering all three arches the harness supports.

## Out of scope

- A check that pins probe literals to the protocol constants: deferred to PR #238's naming change, tracked by `docs/decisions/init-cfg-probes-are-not-checked.md`.
- Equality or shared-source checks between the two ports' `init.cfg`.
- Folding `unpack.recipe` into `init.cfg`, or renaming the disk `/init.cfg`.
- A loop guard for nested `conf` (`docs/decisions/init-conf-nesting-has-no-loop-guard.md`).
