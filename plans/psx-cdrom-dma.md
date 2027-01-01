# PSX CD-ROM DMA — `cdd` moves each sector with DMA channel 3

> **Status:** executed (2027-01-01). Base: `main@b5c18168` (#259 merged; the draft was written against `main@d37bf19`). Implementation and V evidence are recorded in `plans/psx-cdrom-dma-impl.md`; no merge was performed. **Depends on PR #259** (`plans/psx-cdrom-root.md`): satisfied at merge commit `b5c18168447d48c3c631cf2a887c21a81d2a954e`.
> **Origin:** the maintainer's question during #259: how do open-source PSX libraries read the CD-ROM, and can RosX use DMA. The maintainer approved three choices: `cdd` programs the channel itself, completion is polled. Double speed was first left out; the maintainer then asked why, and approved M4, which measures it after DMA.
> **Evidence base:** `apps/cdd/src/{lib,main}.rs` and `arch/mips/psx/src/main.rs` at `d4faedd7` (the #259 head); `usrlib/src/io.rs`; `docs/architecture/psx.md`; PCSX-Redux `b9df8e0d` (`src/core/cdrom.cc` `dma`, `src/core/psxhw.h` `dmaExec`, `src/core/psxmem.h` `setMADR`); the reference implementations below.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/psx.md` and `docs/architecture/disk-and-blockd.md` first.

## Goal

- A. `cdd` moves a sector from the controller to memory with one DMA transfer, not 2340 byte reads.
- B. A task switch can no longer happen in the middle of a sector copy.

DMA does not promise correct reads while a task uses the CPU all the time. See "The load limit".
- C. The cost of a disc read is measured before and after.
- D. The drive runs at double speed, only if a measurement shows that it helps (M4).

No change to `system/`, `protocol/*`, `kernel/` or the 486 floor. No new dependency. `cdd` gains no `unsafe`; the psx arch crate gains a small amount to enable the channel.

## Reference implementations

Read both before M0. Take the register sequence, not the code: RosX copies no source and adds no dependency.

| Library | Revision | Licence | Files |
|---|---|---|---|
| [psyqo](https://github.com/pcsx-redux/nugget) | `93e03949615287fdd3298b42eb06d60e4caafab9` | MIT | `psyqo/src/cdrom-device-readsectors.cpp` (`dataReady`), `psyqo/src/kernel.cpp` (`enableDma`) |
| [PSn00bSDK](https://github.com/Lameguy64/PSn00bSDK) | `5d9aa2d3dfc7d6e51c2eb942ab4cdbae5571a40a` | core libraries MPL 2.0 | `libpsn00b/psxcd/misc.c` (`CdGetSector`), `common.c` (`CdInit`, the IRQ handler), `cdread.c` |

What they share: on the data-ready interrupt they acknowledge it, request the data (`BFRD`), set `MADR`, set `BCR` to `words | 1 << 16`, write `CHCR = 0x11000000`, and wait for bit 24 of `CHCR` to clear. Both enable channel 3 in `DPCR` first.

Where they differ from this plan:

- Both run in an interrupt handler. `cdd` stays a user task that polls.
- Both read 2048-byte sectors by default. `cdd` reads 2340 bytes (585 words) to check the header. PSn00bSDK reads that size with `CdlModeSize`.
- psyqo lowers the bus timing register (`0x1323`) for speed. psyqo and PSn00bSDK also set the CD-ROM bus configuration (`0x20943`). RosX writes neither. See M3.

## Today

At `d4faedd7`:

- `CdDrive::drain_sector` sets `BFRD`, polls `DRQSTS`, then calls `CdPorts::read_data` once per byte into `scratch: Vec<u8>`. Each call also writes the bank register, through `IoWindow`.
- After the copy it returns `Fault::Media` if `DRQSTS` is still set or a data-ready cause is pending. This catches a sector that arrived during the copy.
- The header check compares the sector address with the requested block.
- `IO_POOL` on psx grants SIO1 and the four CD registers.
- Nothing in RosX writes `DPCR` or a DMA channel register.

In the pinned emulator:

- A channel 3 transfer starts only when `DPCR` bit 15 is set (`dmaExec`, `isDMAEnabled`).
- The whole transfer happens inside the `CHCR` write. The busy bit clears after a scheduled delay.
- `MADR` keeps the low 24 bits, so a KSEG0 pointer names the right RAM.

**Unverified:** the value of `DPCR` at kernel entry. M0 reads it.

**Unverified:** that a user buffer address on psx is a KSEG0 (or KUSEG) address whose low 24 bits are its RAM offset. M0's spike settles it.

## The load limit

#259 does not require correct disc reads under a busy CPU load. The maintainer decided this on #259, after the load test failed in CI (runs 52934139527 and 52936904553, block 444, `Media`). `docs/todo/psx-disc-reads-fail-under-cpu-load.md` tracks it; #259 adds that file.

DMA removes one cause: a sector that arrives during the copy. It does not remove the other: `cdd` polls, and a woken task does not preempt the running one, so `cdd` can see a sector late. The FIFO then holds a later sector and the header check rejects it. That explanation is reasoning; no measurement confirms it.

So this plan measures the load case and does not gate on it. Do not change the scheduler or raise the retry limit to make it pass.

**The load measurement.** Start `spinner busy &` (from #259; if #259 removed it, use an uncommitted equivalent). Read every disc file with `wc --checksum`. Count the failed reads and the wrong checksums. Do this at least five times. A wrong checksum is a stop: report it to the maintainer.

## Design

**Who programs the channel.** `cdd` does. A DMA-capable task can write any physical address. On psx this adds little, because there is no MMU and every task can already write all RAM. A port with memory protection must not copy this. `docs/decisions/psx-dma-is-programmed-by-user-space.md` records it.

**Who enables the channel.** The kernel, at boot, in `arch/mips/psx`. `DPCR` is one register for all seven channels, so no task gets it. Read, set bit 15, write. Keep the other bits.

**Grant.** Add `IoRange::new(IoSpace::Memory, 0x1f80_10b0, 0x0c)` to `IO_POOL`: `MADR` (`+0`), `BCR` (`+4`), `CHCR` (`+8`). `cdd` takes it with a second `IoWindow::acquire_memory`. A refusal exits, as for the CD window. There is no fallback to byte reads.

**Port trait.** `CdPorts::read_data` goes away. It is replaced by one call:

```rust
#[repr(C, align(4))]
pub struct SectorBuffer(pub [u8; SECTOR_BYTES]);

fn dma_sector(&mut self, buffer: &mut SectorBuffer) -> Result<(), Fault>;
```

`CdDrive` holds a `Box<SectorBuffer>` in place of `scratch`. The `repr` gives the alignment the channel needs, with no `unsafe`.

`RegisterPorts::dma_sector`:

1. Write `MADR` with the buffer address, `BCR` with `585 | 1 << 16`, `CHCR` with `0x11000000`.
2. Read `CHCR` until bit 24 is clear, for a bounded number of reads.
3. On the bound, write `CHCR = 0` and return `Fault::Media`. A channel left running can write into a buffer that is reused.
4. `core::sync::atomic::compiler_fence(Ordering::SeqCst)` before the first write and after the last read, so the compiler does not move buffer accesses across the transfer.

**Command sequence.** Unchanged: `BFRD` off and on, wait for `DRQSTS`, transfer, `BFRD` off.

**The post-copy check goes away.** The transfer completes before `cdd` can be preempted, so a sector that arrives afterwards does not mix with the copied one. Keeping the check would reread good sectors. The header check stays: it catches a newer sector that replaced the FIFO before the transfer started. M2 pins both cases with fake-drive tests.

**Polling.** Completion is polled. A 585-word transfer is short, and no new interrupt line is needed. `DICR` stays untouched.

## Milestones

### M0 — pin the behaviour

1. Check that #259 is merged. Record its merge commit as the new base.
2. Check that the disc checksum test in `tests-integration/tests/cd_rom_flow.rs` runs with no load and passes. Do the load measurement on the unchanged driver and record it.
3. Add `cdd` fake-drive tests for behaviour that must survive: header mismatch causes a new seek; retries stop at the limit.
4. Record the baseline: the time of `wc --checksum` on the largest disc file, in guest time, with no load. Follow the benchmark recording rule of `new-plan-step`.
5. Spike, not committed: enable channel 3, transfer one sector from a user task, compare the 2340 bytes with a byte-read of the same block. Read and record `DPCR` before the write.

Gate: `cargo xtask check`; the psx integration suite; the impl log holds the baseline, the `DPCR` value and the spike result. If the spike fails, stop and ask.

### M1 — enable and grant the channel

- `arch/mips/psx/src/virt.rs`: constants for `DPCR` (`0x1f80_10f0`) and the channel 3 block.
- `arch/mips/psx/src/main.rs`: set `DPCR` bit 15 at boot, before `init` starts; add the range to `IO_POOL`.
- The new `unsafe` needs a decision record and a `style-baseline` raise in this commit (`record-unsafe-or-baseline-raise`).
- `docs/architecture/psx.md`: add the invariant: the kernel owns `DPCR`, channel 3 is user-programmed.

Gate: `cargo xtask check`; the psx integration suite passes unchanged.

### M2 — `cdd` reads with DMA

- `apps/cdd/src/lib.rs`: `SectorBuffer`, `dma_sector`, remove `read_data` and the post-copy check.
- `apps/cdd/src/main.rs`: the second window and `dma_sector`.
- Fake-drive tests: a sector replaced before the transfer is reread; a sector pending after the transfer is accepted with no new seek; a transfer that fails ends with `BFRD` off.
- `docs/architecture/disk-and-blockd.md`: update the `cdd` read description.
- Update the "PIO, not DMA" row in `plans/psx-cdrom-root.md` with a pointer to this plan.

Gate: `cargo test -p cdd`; `cargo xtask check`; the psx integration suite, including the disc checksum test.

### M3 — measure

Repeat the M0 time measurement and the load measurement on the M2 head. Record both values and both SHAs in the impl log and the PR body. If no read fails under load, say so, and propose closing the todo to the maintainer. Do not close it from one measurement set. An emulator time is not hardware evidence, and the PR says so. Do not add the bus timing writes to improve a number: they need hardware evidence.

Gate: the impl log holds the two values; `cargo xtask check`.

### M4 — measure double speed

Start this only after the M3 values are recorded.

The risk: `cdd` polls, and a woken task does not preempt the running one. A sector arrives every 6.7 ms at double speed (13.3 ms at single). If `cdd` misses one, the header check catches it and `cdd` seeks again. Data stays correct, but each miss costs a pause and a seek.

**Tried before, and it crashed.** #259 tried double speed in its M5 (`plans/psx-cdrom-root-impl.md`, "Double speed: measured, rejected"). The mode byte was `0xA0` and the `cdd` unit tests passed. On the emulator, the first doubled read ended in a kernel panic: `exception code 10`, after the emulator logged a reserved opcode at `0x8007896c`. The ROM shell took over, and single speed stayed. #259 suspected corrupt bytes in the loaded program; that was not proven. The run used the driver before its sector integrity fix (`aecdb8d1`) and before DMA, so a new try can behave differently. Read that entry first.

1. Set bit `0x80` in the `SETMODE` parameter that `cdd` sends (`0x20` becomes `0xA0`). psyqo sets the same bit in `cdrom-device-readsectors.cpp`. Then, before any timing, boot and run the disc checksum test. A panic, a fault in a loaded program or a wrong checksum rejects double speed: record it, stay at single speed and skip steps 3 and 4.
2. **Unverified:** the pinned emulator delivers sectors twice as fast with this bit. #259 found that `applyMode` in `src/core/cdrom.cc` reads bit 7 as double speed; settle the rate with the idle measurement.
3. Time the same large read at single and at double speed, on the same head, idle. Do the load measurement at both speeds. Run each timed case at least three times. Count the re-seeks in each case with a temporary print that is not committed.
4. Keep double speed only if it is clearly faster when idle (outside the spread of the runs) and has no more failed reads under load than single speed. Any wrong checksum rejects it. Otherwise stay at single speed.
5. Record the values and the choice in the impl log, the PR body and `docs/decisions/psx-cdd-drive-speed.md`.

Gate: `cargo test -p cdd`; `cargo xtask check`; the psx integration suite, when double speed stays. The result is an emulator result.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the psx suite.

## Out of scope

- Correct reads under a busy CPU load, and any scheduler change: the todo named in "The load limit".
- Interrupt-driven completion (`DICR`).
- Bus timing registers, and any real-hardware claim.
- DMA for other devices, and a kernel DMA interface.
- A multi-sector transfer that skips the 2340-byte header check.
