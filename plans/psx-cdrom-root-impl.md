# psx CD-ROM root — implementation evidence log

Parent document: `plans/psx-cdrom-root.md`. Base: `main@c16b3bc`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **cdd binds the IPC class `cd`** (stem `cdd`, service path `cd/cdd0`), serving the generic block family: `Probe` (2048-byte blocks), `Read`, `Flush` (no effect); `Write` answers `BlockError::Unsupported`. No wire change — the block protocol family is generic and the class string is the only new name. The init.cfg probe is `service rom:cdd cd`, a class-only probe following x86's `service rom:atad ata` (`probe_ready` in `apps/init/src/main.rs` connects by class when the probe has no `/`). On the blockd side, `provider_source` maps class `cd` to source `cd0`, so the device is `cd0d0` — matching the plan's boot plan `run rom:mount cd0d0 /`.
- **The spike is a user-level app** (`apps/cd-spike`, temporary, not committed), not a kernel module: it exercises the exact path cdd will take — `IoAcquire` over a `PsxPlatform::IO_POOL` entry, `EventSource::<KernelTransport>::bind("irq/irq2")`, `Syscall::irq_subscribe(2)`, a `Selector` waitset with a timer slice, HINTSTS double-read, HCLRCTL ack and `Syscall::irq_clear`. Temporary wiring (workspace member, `USER_APPS` 52→53, `PSX_APPS` 29→30, `APP_DIRECTORIES` 52→53, the IO_POOL entry, one init.cfg line) was reverted before the commit; the tree is clean apart from this log.
- **Launch-time methodology (M0 baseline, to be reused verbatim at M5):** host-side wall time from sending the command over SIO1 TCP (127.0.0.1:45761) to the app's first console output — `/srv/echo` → `[IPC Server] BulkEcho`, `ted` → the first `\x1B[2J` screen clear, `shell` → the nested `ROSE Shell` banner. `echo` needs its absolute path on psx: it lives in `/srv`, which `SEARCH_PATH` excludes (`apps/shell/src/launcher.rs::resolve`). Foreground jobs block the shell (`wait_for_foreground`), so the `{name} started` line never prints for them; the app's own first output is the only uniform signal.
- **Integration cases that write outside `/tmp` on psx** (M0 enumeration, for M4):
  - `ipc_vfs` — the only case that runs on psx today and writes outside `/tmp`: the `vfs` app hardcodes root-absolute paths (`/notes.txt`, `/blob.bin`). M4 must retarget it (a path argument to `vfs`, or the test's expectations change with the read-only root).
  - `ram_root` — the plan's named candidate: every write (`mkdir /ramroot`, the copies, `/ramroot/made`) stays inside its own ramfs mount, so it would still pass with a read-only `/`. It remains skipped on psx (`requires_boot_disk`; the psx disc attaches via `-iso`, which is not the harness boot-disk concept). No retarget needed, just the note.
  - Not running on psx, for completeness: `ted_edit`, `disk_boot`, `elf_launch_failure` (behind `requires_boot_disk`); the ATA write flows (`ata_write`, `partitioned_hdd_flow`, `fat_partition_flow`, `vfs_hdd_flow`, …, behind `requires_ata`); `fsbench` (`#[ignore]`, writes `/fsbrun` by default, argument-overridable).

## Milestones

### M0 — pin the behaviour

**Spike.** `apps/cd-spike` (temporary, deleted before the commit) drove the CD-ROM controller through the exact cdd path over the four-register window `0x1f80_1800` (len 4, `IoSpace::Memory`): bank-select via reg0 writes, commands through reg1/reg2, status via reg0 reads and reg3 bank reads, sector data via reg2. Sequence: `Setmode 0x20` (single speed, 924h) → `Setloc 00 02 16` → `ReadN` → capture one sector on the first DataReady → `Pause` → drain → `Setloc 00 02 33` → `ReadN` → capture → `Pause`. Every cause was waited on through a `Selector` (EventSource on `irq/irq2` + a 250 ms timer slice); the timer slice polls HINTSTS as a backstop and counted zero hits. Disc: the committed `fs/iso9660/fixtures/rosx-test.iso` (xorriso 1.5.6, 219136 bytes = 107 sectors, PVD at block 16, `data.bin` pattern blocks at 33–37). Run: pinned PCSX-Redux `b9df8e0d` with `-loadexe <spike psexe> -iso <fixture> -run -interpreter -8mb -no-ui -portable <dir>`, spike launched from the shell.

**The plan's four questions, answered on the pinned emulator:**

1. **A bare 2048-byte `.iso` is accepted without a cue file.** The emulator log prints `Loaded CD Image: ...rosx-test.iso[2048]` and synthesizes track 1 at 00:02:00 (`CD-ROM Label: ROSXISO`). Data sectors are served byte-exact: LBA 16 reads back the PVD (`01 43 44 30 30 31 01`, `pvd_shaped=true`), LBA 33 reads back `data.bin`'s pattern — `0x0b` in 2048/2048 bytes.
2. **The 924h header** (Setmode 0x20, `getBuffer()` = frame+12): `MSF BCD absolute (lead-in included: LBA 16 → 00 02 16, LBA 33 → 00 02 33) | mode byte 0x02 | 00 00 08 00 | 00 00 08 00`, data at offset 12 when the mode byte is not 1. A sector read is 0x924 = 2340 bytes. `Setloc` takes absolute MSF BCD; `Setmode` mode bits `(m & 0x30) >> 4`: 2 = 924h (0x20 = single speed + 924h).
3. **Init works after `-loadexe`.** Init's INT3 (ack) and INT2 (complete) both arrived; the whole sequence ran to completion in 580 ms wall. HSTS at rest read `0x18` (PRMEMPT|PRMWRDY).
4. **Each drive interrupt reaches a subscribed task exactly once.** Totals: `events=18 polls=0 glitches=0 extras=[01, 01, 01, 01, 01]` — 13 expected causes (Init ack+complete, Setmode/Setloc/Setloc acks, ReadN ack+DataReady ×2, Pause ack+complete ×2) plus 5 read-ahead DataReady sectors, each delivered as exactly one IRQ2 event; the HINTSTS double-read never differed; the poll backstop was never needed. The read-ahead extras are the plan's "a sector read too late is skipped with no error flag" made visible: between `ReadN` and `Pause` the drive keeps reading at single speed, and cdd must expect DataReady causes it did not ask for (the header check is what catches a lost one).

**Register model verified (input to M3's register part):** port 0 write = ADDRESS (`m_registerAddress = value & 3`; bits 1–0 select the sub-register for ports 1/2, bit 0 selects the bank for port 3). Port 1 read = RESULT (response FIFO). Port 2 read = RDDATA (draining the sector drops DRQSTS; BFRD must be rewritten per sector). Port 3 read: bank 0 = HINTMSK (readable; the top three bits always read 1 — the spike's `0xff` readback is mask `0x1f | 0xe0`, not an anomaly), bank 1 = HINTSTS (cause in bits 0–2, `| 0xe0`). Port 3 write: regAddr 0 = HCHPCTL (BFRD = 0x80), regAddr 1 = HCLRCTL (only 0x07/0x1f acknowledged; anything else pauses the emulator). HSTS bits: BUSYSTS 0x80, DRQSTS 0x40, RSLRRDY 0x20, PRMWRDY 0x10, PRMEMPT 0x08. The default interrupt mask is already 0x1f (causes 1–5), so cdd need not write HINTMSK for interrupts to flow; writing it explicitly stays harmless.

**Baseline (pre-spike image, pinned emulator, interpreter mode):**

- `mem` at the prompt, two samples: used 4502/4526 KiB (57%), free **3305/3281 KiB**, total 7807 KiB, largest free block 2042/2023 KiB, 30 free blocks. The decision record `docs/decisions/psx-roster-capacity-trim.md` pins 3305 KiB — within boot-to-boot spread of the second sample; M5 compares like against like with the methodology above.
- Launch times (host-side wall to first output): `/srv/echo` **204.1 ms**, `ted` **326.4 ms**, `shell` (nested) **438.8 ms**.

**Gate:** `PASS m0-gate exit=0 head=dfaa1157d315 seconds=177` (`cargo xtask check`, suite log `target/suite-logs/m0-gate.log`). The temporary spike wiring was reverted (`git status` clean apart from this log) before the gate ran, so the gate proves the reverted tree, not the spike.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | `nohup <emulator> &` inside a foreground harness command died with the command's process group (log ended at "[PSX] RAM", no trace); relaunched through the harness background mechanism | ENV-TRAP | 1 round
M0 | the baseline script timed out waiting for the `rose>` prompt: the SIO1 TCP server does not replay pre-connect output and the prompt had scrolled past; fixed by eliciting a fresh prompt with a bare `\r` | ENV-TRAP | 1 round
M0 | `echo` would not launch by name from the psx shell: it lives in `/srv`, which `SEARCH_PATH` excludes; the baseline launched `/srv/echo` and the methodology names it | MISSING-FACT | 0
