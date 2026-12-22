# Release assets for all ports — implementation evidence log

Parent document: `plans/release-assets-all-ports.md`. Base: `main@63ca205`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The log header says `Base: main@63ca205`; the plan and `resume.sh` say the branch is against `main@ca6f913` (the riscv64 port merge). The header line is stale; the branch point is `ca6f913`.
- `actionlint` and `shellcheck` are not installable on this session's host: no `go`, no `pip`, no `sudo`, no network to `github.com` (curl times out). The M1/M3 gates fall back to their named alternative (a YAML parse); the M2 `shellcheck` gate is recorded as not run, for the cause above.
- `qemu-system-riscv64` IS installed here, so the plan's "the first release run is the evidence" fallback is not needed: the pinned `virt` command boots the built kernel and ROM to the `rose>` prompt locally (M0 below), which is the command `run.sh` will carry.
- The multi-path artifact layout question (first **Unverified:** claim) is settled without workflow logs: the single-file case is proven by the existing production flow (the release job today downloads the single-file `rosx-x86_64` artifact and gzips `rosx-boot-disk.img` from the destination root), and M2 stages the riscv64 files into one flat directory before uploading, so the layout stops mattering — the plan's own fallback.

## Milestones

### M0 — pin the behaviour

No tree changes; characterisation on the unchanged head `a836e127adb4`.

Builds (cold `target/` on this host), each `cargo xtask build <arch>` ended with its boot-medium line:

```
$ ls -l target/rosx-i486-boot-disk.img target/rosx-boot-disk.img target/rosx-riscv64/release/riscv64 target/rosx-riscv64-user/rom.img
-rw-rw-r-- 1 ghisi ghisi 67108864 Dec 20 23:25 target/rosx-boot-disk.img
-rw-rw-r-- 1 ghisi ghisi 67108864 Dec 20 23:26 target/rosx-i486-boot-disk.img
-rw-rw-r-- 1 ghisi ghisi  2344671 Dec 20 23:26 target/rosx-riscv64-user/rom.img
-rwxrwxr-x 2 ghisi ghisi   400416 Dec 20 23:27 target/rosx-riscv64/release/riscv64
```

Proves: both arch builds leave the exact paths the workflows upload and the plan names; riscv64 leaves the kernel ELF and ROM where the runner resolves them (`docs/architecture/boot-media-and-harness.md`).

Compressed sizes (the release assets' magnitude):

```
$ gzip -9 -c target/rosx-i486-boot-disk.img | wc -c   # x86_32 disk
1416574
$ gzip -9 -c target/rosx-boot-disk.img | wc -c        # x86_64 disk
1519851
```

Proves: each gzipped boot disk is ~1.4–1.5 MiB — comfortably an ordinary release asset.

riscv64 boot of the pinned command (`qemu-system-riscv64` is installed on this host):

```
$ timeout 60 qemu-system-riscv64 -machine virt -cpu rv64 -smp 1 -m 256M -display none \
    -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon \
    -kernel <abs>/target/rosx-riscv64/release/riscv64 \
    -initrd <abs>/target/rosx-riscv64-user/rom.img -no-reboot
```

The boot log (`target/`-side capture in `~/tmp/opencode/riscv-boot.log`, 98 lines) shows the seven-step plan to `mount ok device=ram dir=/`, `[INIT] handing over to /bin/shell`, the ROSE banner and the `rose>` prompt before the 60 s timeout killed QEMU. Exit 124 is the timeout's, not a failure.

Proves: the pinned `virt` command boots exactly the two files the tarball will carry, unchanged — the second **Unverified:** claim is settled locally, not deferred to the first release run. `run.sh` carries this command.

actionlint / shellcheck: not installable (see Decisions taken). Recorded as the baseline state; M1/M3 use the YAML-parse fallback the plan names.

Gate:

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
PASS check exit=0 head=a836e127adb4 seconds=54
```

All three **Unverified:** claims are settled. M0 done.

### M1 — x86_32 boot disk artifact

Edit: `.github/workflows/ci.yml` `build-x86_32` gains an `Upload unified boot disk` step after the kernel-ELF-and-ROM upload: `actions/upload-artifact@v4`, `if: github.event_name == 'push'`, `name: rosx-x86_32-boot-disk`, `path: target/rosx-i486-boot-disk.img`, `if-no-files-found: error`. The name matches the artifact `build-artifacts.yml` already uploads, so the release job and the manual workflow agree.

Gate — actionlint is not installable (Decisions taken), so the plan's named fallback ran:

```
$ python3 -c "import yaml; yaml.safe_load(...)"   # both workflow files
ci.yml and build-artifacts.yml parse; build-x86_32 carries the two
push-only uploads: rosx-x86_32 (kernel+ROM) and rosx-x86_32-boot-disk
(single path, if-no-files-found: error)
```

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
PASS check exit=0 head=8e9f5ff0b0e5 seconds=24
```

Proves: the gate is green on the commit that carries the new upload step. M1 done.

### M2 — riscv64 package

Edits:

- `.github/package-riscv64.sh` (new, executable): stages the three payload files into one flat directory — the kernel ELF as `riscv64`, the ROM as `rom.img`, and `.github/riscv64-run.sh` copied as `run.sh` (chmod +x). Refuses a missing input naming the build command that produces it; usage error exits 2, missing file exits 1.
- `.github/riscv64-run.sh` (new, executable): the `run.sh` template. Resolves its own directory, `exec`s the pinned `virt` command (`-machine virt -cpu rv64 -smp 1 -m 256M -display none -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon -kernel riscv64 -initrd rom.img -no-reboot`), appends `"$@"` last, and names `arch/riscv/riscv-runner/src/lib.rs` as the command's source.
- `.github/workflows/ci.yml` `build-riscv64`: the two-path `rosx-riscv64` upload is replaced by a push-only `Stage the riscv64 release package` step (`.github/package-riscv64.sh target/rosx-riscv64/release/riscv64 target/rosx-riscv64-user/rom.img target/riscv64-release`) and an `Upload the riscv64 release package` step uploading that single flat directory as `rosx-riscv64`. Staging where the files are built keeps the release job a pure download-tar-publish step and makes the artifact layout matter-free (Decisions taken).
- `docs/todo/release-run-sh-drifts-from-the-riscv-runner.md` (new): the out-of-scope drift check between the template and the runner, with its trigger.

Gate — script run against the M0 build:

```
$ .github/package-riscv64.sh target/rosx-riscv64/release/riscv64 target/rosx-riscv64-user/rom.img target/riscv64-release
$ ls -l target/riscv64-release/
-rwxrwxr-x 400416 riscv64
-rw-rw-r-- 2344671 rom.img
-rwxrwxr-x     830 run.sh
```

Exactly the three required files. Error paths: bare call prints usage, exits 2; a missing kernel names the path and the build command, exits 1.

Boot of the staged package with its own `run.sh` (QEMU is available):

```
$ timeout 60 ./target/riscv64-release/run.sh
... (rose> prompt reached; exit 124 is the timeout, not a failure)
```

Proves: the tarball's payload boots from the flat layout — unpack, `./run.sh`, shell — with the exact command the runner carries.

`shellcheck`: not installed on this host (Decisions taken); recorded as not run. YAML parse of `ci.yml` shows `build-riscv64` with the stage step and the single-directory upload.

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
PASS check exit=0 head=dbe55dd71b87 seconds=26
```

Proves: the gate is green on the commit that carries the packaging script, the template and the replaced upload. One fix inside M0–M2 was needed and is recorded here rather than as a deviation: the new `docs/todo/` file first failed `check-style` (missing `---` front-matter fence and final newline); the fix landed before the commit. M2 done.

### M3 — release job

Edit: `.github/workflows/ci.yml` `release`:

- `needs: [test, build, build-x86_32, build-riscv64]` — no integration gating, per the plan.
- Downloads the three artifacts: `rosx-x86_64` and `rosx-x86_32-boot-disk` (single-file artifacts, flat at the destination — the layout the current release job already proves in production) and `rosx-riscv64` into `riscv64-pkg/`.
- `Compress the boot disks`: renames `rosx-boot-disk.img` to `rosx-x86_64-boot-disk.img`, gzips both disks with `-9`, renames the x86_32 result to `rosx-x86_32-boot-disk.img.gz`. The old `rosx-boot-disk.img.gz` entry is dropped (the rename breaks fixed-URL fetchers; accepted by the plan, called out in the PR body).
- `Package the riscv64 tarball`: finds the staged directory by its `run.sh` (`dirname $(find riscv64-pkg -name run.sh -type f -print -quit)`) and tars `riscv64 rom.img run.sh` from there — robust to whether the single-directory artifact unpacks flat or under one directory level, which no reachable run log can settle on this host.
- `files:` lists exactly `rosx-x86_64-boot-disk.img.gz`, `rosx-x86_32-boot-disk.img.gz`, `rosx-riscv64.tar.gz`.

Gate — actionlint not installable (Decisions taken), YAML-parse fallback:

```
$ python3 -c "... yaml.safe_load ... release needs"
release needs: ['test', 'build', 'build-x86_32', 'build-riscv64']
$ grep -n "files:" -A4 .github/workflows/ci.yml
315:          files: |
316-            rosx-x86_64-boot-disk.img.gz
317-            rosx-x86_32-boot-disk.img.gz
318-            rosx-riscv64.tar.gz
```

Simulation of the package and compress steps against the M0/M2 builds, both artifact layouts:

```
$ tar -tzf rosx-riscv64-flat.tar.gz ; tar -tzf rosx-riscv64-nested.tar.gz
riscv64 / rom.img / run.sh        (both layouts, identical)
$ tar -xzf rosx-riscv64-flat.tar.gz -C unpack && timeout 45 ./unpack/run.sh
rose> reached                     (the tarball boots as shipped)
```

Proves: the release job's two run-steps produce the three assets from the real build outputs, and the riscv64 asset boots unpacked. The end-to-end proof remains the first release after merge (V lists what to check there).

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
```

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
PASS check exit=0 head=85d062aaced6 seconds=24
```

Proves: the gate is green on the commit that carries the new release job. M3 done.

### M4 — docs

Edits:

- `docs/architecture/riscv64-virt.md` CI paragraph: both workflows stage the kernel ELF, ROM and `run.sh` through `.github/package-riscv64.sh` into one flat directory uploaded as `rosx-riscv64`; the release job tars it; the port still has no disk artifact.
- `docs/architecture/boot-media-and-harness.md`: a new **Release assets** paragraph after the unified-boot-disk paragraph — the three asset names, the push-only x86_32 disk upload (`rosx-x86_32-boot-disk`), the gating (`test`, `build`, `build-x86_32`, `build-riscv64`), what the release deliberately does not have, and the shared staging script.
- `.github/workflows/build-artifacts.yml` `build-riscv64`: the two-path upload is replaced by the same staging script + single-directory upload as `ci.yml` (keeping the file's `retention-days: 1`), so the manual workflow cannot drift from the release layout. The x86_32 disk upload there already matched `rosx-x86_32-boot-disk`; untouched.

Gate:

```
$ python3 -c "yaml.safe_load(build-artifacts.yml)"  -> yaml-ok
$ grep -rn "rosx-boot-disk.img.gz" (docs, workflows)
only the explanatory comment in ci.yml's release job; no doc still names the old asset
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
```

The docs now name the final asset names.

```
$ bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check
PASS check exit=0 head=c3e3b60e55ef seconds=25
```

Proves: the gate is green on the commit that carries the doc and workflow updates. M4 done.

## V — merge evidence

`cargo xtask verify` was NOT run, by the plan's own decision: nothing in this branch touches the kernel, `system/`, `protocol/*`, the harness or boot code — the diff is two workflow files, one new workflow-side script, one `run.sh` template, two docs and this log. The evidence the plan asks for:

```
suite: check
head:  03306f879b52
exit:  0
elapsed: 26 s
verdict: PASS check exit=0 head=03306f879b52 seconds=26
```

Review round 1 (2026-12-21) required this section to carry the run the PR body cites. The later run, on the docs-only head `98942cae073e`:

```
verdict: PASS check exit=0 head=98942cae073e seconds=24
```

`03306f879b52` is the last head that carries a workflow change; every head after it adds docs only. Round 2's note required the final head to hold a verdict of its own; the gate was re-run on the clean tree at `1c8f727eb077`:

```
verdict: PASS check exit=0 head=1c8f727eb077 seconds=25
```

The commit that records this verdict edits only this log: a docs-only edit changes no gate, so the note this sentence is is the record the round asked for — the regress stops here rather than chasing a verdict per recording commit.

Build and boot evidence it rests on: M0's three `cargo xtask build` runs on this host (all files at the workflow's paths), the manual pinned-`virt` boot to `rose>`, the staged-package boot through `run.sh` (M2) and the unpacked-tarball boot (M3). Sizes: gzipped x86_64 disk 1519851 B, gzipped x86_32 disk 1416574 B.

The release job runs only on `push` to `main`, so the end-to-end proof is the first release after merge. Check there:

1. The release carries exactly three assets: `rosx-x86_64-boot-disk.img.gz`, `rosx-x86_32-boot-disk.img.gz`, `rosx-riscv64.tar.gz`.
2. The two disk gzips unpack to 67108864-byte images and boot (x86_64 via any QEMU IDE attach, x86_32 likewise — both are the same unified-disk recipe M0 built).
3. `tar -tzf rosx-riscv64.tar.gz` lists `riscv64`, `rom.img`, `run.sh`; unpacking and `./run.sh` reaches the `rose>` prompt (the command M2/M3 proved on this host; the CI runner's `qemu-system-riscv64` version may differ).

## Review round 1 (2026-12-21)

Review by `rghisi` (COMMENTED, head `98942cae073e`): three required findings.

1. **CI `Integration Tests (x86_32)` failed at `98942ca`** — `ne2k_watch_receives_pushed_frame` (`tests-integration/tests/ne2k_watch.rs:54`). The diff touches no kernel, harness or NIC code; the failure sits in the load-sensitive class the flakiness assessment already documents (`plans/integration-flakiness-assessment-2026-11-20.md` rates `ne2k_watch` Med under load and calls it retry-tolerant; the skill rule is that only a second failure is real). Action taken: the job was re-run — run 50696907995, same head `98942cae073e` — and **completed with `success`** on `Integration Tests (x86_32)` (whole run `success`, 2026-12-21). First failure, second pass: flake, recorded per the review's "re-run the job to green" branch; the PR body's `Not verified` line for it is removed.
2. **V section cited `03306f879b52` while the PR body cited the `98942cae073e` run** — fixed: the V section now records both verdict lines and states which head carries the workflows and which are docs-only.
3. **PR body lacked `Where reality differed from the plan`** — fixed in the body: the section now states the two facts the review named (the artifact layout was settled without run logs; the tar step handles both layouts).

## Review round 2 (2026-12-21)

Review by `rghisi` (COMMENTED, head `1c8f727eb077`): no required findings; two notes.

1. **No `cargo xtask check` verdict for `1c8f727`** while the V section claimed every docs-only head is re-gated. Fixed: the gate ran on the clean tree at `1c8f727eb077` (`PASS check exit=0 head=1c8f727eb077 seconds=25`, recorded in the V section), and the V section's wording now stops the regress — the recording commit is itself the docs-only note.
2. **`Where reality differed from the plan` said "two claims" but listed three bullets.** Fixed in the PR body: the two layout bullets merged into one, so the section states two claims settled by the plan's fallbacks with two bullets.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M2 | the file-writing tool dropped the final newline of the new docs/todo file and check-style failed the first M2 gate run (front-matter fence missed too); fixed before commit | ENV-TRAP | one failed gate run plus a re-run
M0-M4 | no network on the host for most of the session: git push and gh api failed until after M4; commits accumulated locally and pushed in one batch | ENV-TRAP | several push retries; verdicts pushed late
M0 | actionlint and shellcheck not installable (no go/pip/sudo/network); the plan's named YAML-parse fallback ran instead | ENV-TRAP | gates cover YAML structure only, not actionlint's semantics
