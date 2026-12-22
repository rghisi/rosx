# Release assets for all ports — x86_64, x86_32 and riscv64 on every release

> **Status:** planned (2026-12-20). Written against `main@ca6f913`. Nothing in this plan is built yet.
> **Origin:** every push to `main` creates a GitHub release, but only the x86_64 boot disk is attached. The x86_32 and riscv64 ports are complete enough to boot and are built in CI already, yet users cannot download them.
> **Evidence base:** `.github/workflows/ci.yml` (jobs `build`, `build-x86_32`, `build-riscv64`, `release`), `.github/workflows/build-artifacts.yml`, `arch/riscv/riscv-runner` (the pinned QEMU command), `xtask/src/arch.rs` (boot disk paths), `docs/architecture/boot-media-and-harness.md`, `docs/architecture/riscv64-virt.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. Every release carries three assets: `rosx-x86_64-boot-disk.img.gz`, `rosx-x86_32-boot-disk.img.gz` and `rosx-riscv64.tar.gz`.
B. The x86_64 asset is renamed from `rosx-boot-disk.img.gz`; the x86_32 disk is uploaded by `build-x86_32`; the riscv64 tarball holds the kernel ELF, `rom.img` and a `run.sh` with the pinned QEMU `virt` command.
C. The `release` job waits for `test`, `build`, `build-x86_32` and `build-riscv64` — no integration gating (a merged branch has passed integration), no `SHA256SUMS`, no generated release notes.

Nothing changes in the kernel, `system/`, `protocol/*`, `unsafe` counts or the 486 floor. The plan PR and the work PR touch workflow, a packaging script and docs only.

## Today

- `release` (`ci.yml`, push only, `needs: [test, build]`) downloads `rosx-x86_64`, gzips `rosx-boot-disk.img` and publishes `rosx-boot-disk.img.gz` through `softprops/action-gh-release@v2`. The tag is the UTC timestamp `YYYY-MM-DD-HHMMSS`.
- `build-x86_32` runs `cargo xtask build x86_32` and uploads only `target/rosx-i486/release/rosx-x86_32` and `target/rosx-i486-user/rom.img` as `rosx-x86_32`. The unified boot disk `target/rosx-i486-boot-disk.img` exists after that build (`xtask/src/arch.rs`) but is not uploaded in `ci.yml`. `build-artifacts.yml` (manual) uploads it as `rosx-x86_32-boot-disk`.
- `build-riscv64` runs `cargo xtask build riscv64` and uploads `target/rosx-riscv64/release/riscv64` and `target/rosx-riscv64-user/rom.img` as `rosx-riscv64`. The port has no boot disk: `FlowSupport { boot_disk: false }`; QEMU's `virt` loads OpenSBI itself.
- The pinned riscv64 command (`arch/riscv/riscv-runner`): `qemu-system-riscv64 -machine virt -cpu rv64 -smp 1 -m 256M -display none -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon -kernel <elf> -initrd <rom> -no-reboot`; never `-nographic`.
- The uploaded paths are flattened by `download-artifact` per artifact name; the multi-path riscv64 and x86_32 artifacts keep their `target/...` directory structure only if the upload root says so. **Unverified:** the exact layout a downloaded multi-path artifact has (M0 settles it from the workflow run logs or a local `actions/upload-artifact` rule check; if no run log is reachable, M2 stages the files into one flat directory before uploading so the layout stops mattering).
- **Unverified:** that `qemu-system-riscv64` boots the tarball's `run.sh` command unchanged — the session may lack QEMU; if so the first release run is the evidence and the evidence log records it as such.

## Design

- **Rename, do not alias.** The x86_64 asset becomes `rosx-x86_64-boot-disk.img.gz`. Anyone fetching `rosx-boot-disk.img.gz` by fixed URL breaks; that is accepted and called out in the PR body.
- **The tarball is packaged where the files are built.** `build-riscv64` stages `riscv64`, `rom.img` and `run.sh` into one directory and uploads that single flat directory as an artifact `rosx-riscv64`; the release job tars it. That keeps the release job a pure download-gzip-publish step. The packaging logic lives in one small script under `.github/` (shell, no third-party actions), so a maintainer can run it locally.
- **`run.sh` carries the pinned command and nothing else.** It resolves its own directory, starts `qemu-system-riscv64` with the flags above, and passes no extra arguments through except `"$@"` appended last so a user can add `-accel` or `-m`. Where the command is duplicated from `riscv-runner`, the script names that file, so a change to the runner is a known edit; a drift check is left out of scope (`docs/todo/`).
- **Gating.** `release` gets `needs: [test, build, build-x86_32, build-riscv64]`. The new uploads run on `push` only, like the existing ones.
- **Artifact names stay stable** (`rosx-x86_64`, `rosx-x86_32-boot-disk`, `rosx-riscv64`) so `build-artifacts.yml` and the release job agree; the existing `rosx-x86_32` kernel-and-ROM artifact stays as it is.
- Principles: the kernel is untouched; the runner stays the single authority on the QEMU command (the script copies it, it does not redefine it).

## Milestones

### M0 — pin the behaviour
Characterisation checks that pass on the unchanged tree; they settle every **Unverified:** claim above.
- `cargo xtask build x86_32` and `cargo xtask build riscv64` leave `target/rosx-i486-boot-disk.img`, `target/rosx-riscv64/release/riscv64` and `target/rosx-riscv64-user/rom.img` (list them with `ls -l`).
- `gzip -9 -c target/rosx-i486-boot-disk.img | wc -c` and the same for the x86_64 disk: record both sizes in the evidence log.
- If `qemu-system-riscv64` is installed: boot the command above by hand against those two files to the shell prompt (load `qemu-integration-debugging` first). If it is not, record that and leave the claim **Unverified** for V.
- If `actionlint` is installable, run it over the current workflows and record the baseline findings.
Gate: the commands above and their outputs are in `plans/release-assets-all-ports-impl.md`; `cargo xtask check` is green.

### M1 — x86_32 boot disk artifact
In `ci.yml` `build-x86_32`, add an `upload-artifact@v4` step (push only, `if-no-files-found: error`) for `target/rosx-i486-boot-disk.img` named `rosx-x86_32-boot-disk`.
Gate: `actionlint` (or a YAML parse) is clean; `cargo xtask check` is green.

### M2 — riscv64 package
Add the packaging script and `run.sh` template under `.github/` (name it by what it does, for example `.github/package-riscv64.sh`); `build-riscv64` runs it after the build and uploads the staged directory as `rosx-riscv64`, replacing the current two-path upload. Run the script locally against the M0 build and boot the result with `run.sh` (shell prompt reached) when QEMU is available.
Gate: the script run produces a directory with exactly `riscv64`, `rom.img`, `run.sh`; `shellcheck` is clean if installed; `cargo xtask check` is green.

### M3 — release job
In `ci.yml` `release`: `needs: [test, build, build-x86_32, build-riscv64]`; download the three artifacts; rename and gzip the x86_64 disk; gzip the x86_32 disk; `tar -czf rosx-riscv64.tar.gz` the staged directory; publish the three files. Drop the old `rosx-boot-disk.img.gz` entry.
Gate: `actionlint` clean; `grep -n "files:" -A4 .github/workflows/ci.yml` shows exactly the three asset names; `cargo xtask check` is green.

### M4 — docs
Update the CI paragraph of `docs/architecture/riscv64-virt.md` (the riscv64 release asset is the tarball; there is still no disk) and the release/boot-media text in `docs/architecture/boot-media-and-harness.md` (the three assets, their names, the x86_32 disk upload). Update `build-artifacts.yml` to the same artifact layout so the manual workflow does not drift.
Gate: the docs name the final asset names; `cargo xtask check` is green.

### V — merge evidence
`cargo xtask check` on the final head through the `xtask-verify` skill. The release job runs only on push, so the end-to-end proof is the first release after merge: the evidence log lists what to check there (three assets attached, sizes, the riscv64 tarball boots with `run.sh`). `cargo xtask verify` is not required — no kernel, harness or boot code changes; the log states that and cites M0's builds.

## Out of scope

- Release notes, `SHA256SUMS`, a riscv64 disk image, and keeping the old x86_64 asset name — decided against.
- Integration gating of the release — a merged branch has passed integration.
- A drift check between `run.sh` and `riscv-runner` — `docs/todo/release-run-sh-drifts-from-the-riscv-runner.md`.
