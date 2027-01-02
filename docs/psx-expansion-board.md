# PSX expansion board: design note

Status: proposal. No board exists and no RosX code uses one. Written 2027-01-02.
Emulation plan: `plans/psx-expansion-board-emulation.md`.

A board for the PlayStation parallel port with 8 MiB of RAM and an RP2350B that
bridges SD storage, SPI Ethernet and experiments. It needs a console that has the
port: SCPH-9000 and later, and the PSone, do not (psx-spx documents the port as
absent on newer boards; the exact first model is from memory).

## How sure each claim is

- **Datasheet:** ISSI IS66/67WVE4M16, Rev. D3, September 2022.
- **psx-spx:** community hardware documentation; not checked on a console.
- **Emulator:** measured with throwaway programs on PCSX-Redux `b9df8e0d`.
- **Design:** our choice or inference. Unverified until built.

## Port (psx-spx)

D0-D15, A0-A23, `/RD`, `/WR0`, `/WR1`, `/CS0`, `/IRQ10`, `DREQ5`, `DACK5`,
`/RESET`, a system clock, 3.5 V and 7.5 V. There is no wait pin: every access
finishes within the programmed timing.

## Parts

| Role | Part |
|---|---|
| RAM | `IS66WVE4M16EBLL-70BLI` (64 Mbit PSRAM, 4M x 16, 2.7-3.6 V, 48-ball TFBGA) |
| Bridge | RP2350B |
| Region decode | one 74LVC138 |
| Glue | one OR gate, three AND gates |

The `E` variant was chosen because the maintainer heard it is recommended for new
designs; neither the datasheet nor a search confirmed this. `TBLL` has the same
ball map and drops the 8 us chip-select limit on reads, so either can be fitted.
The `ALL`/`EALL` suffixes are 1.8 V parts and must not be used.

## Address map

| CPU address | Selects | Condition |
|---|---|---|
| `0x1F000000`-`0x1F7FFFFF` | PSRAM | `/CS0` low, `BOOT` low |
| `0x1F000000`-`0x1F0001FF` | RP2350 boot window | `/CS0` low, `BOOT` high |
| `0x1F802000`-`0x1F8021FF` | RP2350 registers (DEV8) | A23=1, A22=0, A13=1 |

Decode (signals active low unless noted):

- `IOSEL` = 74LVC138 output Y1, with G1=A23, /G2A=A22, /G2B=GND, A=A13, B=C=GND.
- PSRAM `CE#` = `/CS0` OR `BOOT`.
- `OE#` = `/RD`. `WE#` = `/WR0` AND `/WR1`.
- `LB#` = `/RD` AND `/WR0`. `UB#` = `/RD` AND `/WR1`.
- `ZZ#` tied high. `VDD` and `VDDQ` on one rail.
- Console A1-A22 to chip A0-A21; D0-D15 to DQ0-DQ15.

`BOOT` is pulled high and driven by the RP2350, which raises it again on
`/RESET`. The boot loader copies itself to main RAM and clears it.

Board option to keep: gate `CE#` with the strobes as well, so each halfword gets
its own chip-select cycle (see "Open hardware questions").

## Memory rules for software

- The BIOS leaves DEV0 at 512 KiB, 8-bit. Set `0x1F801008` before touching RAM.
  Proposed value `0x00173422`: 8 MiB window, 16-bit, auto-increment, floating
  period, read and write delay 3 cycles (psx-spx field layout; Design).
- **Never allocate the top of the chip.** The configuration register is written
  by two reads then two writes at the highest address (`0x1F7FFFFE`), the third
  access carrying `0000h` (Datasheet, p. 14). A memory test or zeroing loop can
  produce that sequence. Reserve the last 4 KiB (Design).
- Power-up needs 150 us with `CE#` high (Datasheet). `BOOT` high covers it.
- Leave page mode off, its power-up default.
- The RAM is a second region, not a continuation of main RAM.

## Timing

One CPU cycle is 29.5 ns. `-70` parts (Datasheet): address and chip-select access
70 ns, output enable 20 ns, write pulse 46 ns, address to end of write 70 ns,
`CE#` high 5 ns. `E` parts: `CE#` low at most 8 us (about 270 cycles). All parts:
`WE#` low at most 8 us.

Delays of 3 cycles (88 ns) meet these with margin for the gates. Do not plan on
2 cycles: with page mode off the second half of a 32-bit read may need the full
70 ns. Estimated 32-bit read throughput at 3 cycles is about 13.5 MB/s, from the
approximate psx-spx formula; not measured.

## RP2350 pins

| Group | Signals | Count |
|---|---|---|
| Bus, GPIO 0-31 (one PIO window) | D0-D15, A0-A8, `/CS0`, `IOSEL`, `/RD`, `/WR0` | 29 |
| Control | `/IRQ10`, `DREQ5`, `DACK5`, `BOOT`, `/RESET` | 5 |
| Devices | SD card (6), SPI Ethernet (6) | 12 |
| Spare | experiments | 2 |

## Registers (proposed)

16-bit, little-endian, offsets from `0x1F802000`. Offsets below `0x100` are left
alone: the BIOS writes a POST register at `0x041` and PCSX-Redux uses `0x080`.
Each data port is aliased over 4 bytes so a 32-bit load or store works.

The block is split so that each daemon can hold its own window: `IoAcquire` is
exclusive, so no register is shared between storage and network. `0x100`-`0x11F`
belongs to the kernel, `0x120`-`0x13F` to storage, `0x140`-`0x15F` to the network.

| Offset | Name | Access | Meaning |
|---|---|---|---|
| `0x100` | `ID` | R | `0x5258` |
| `0x102` | `VERSION` | R | `0x0001` |
| `0x104` | `CAPS` | R | bit 0 storage, bit 1 network |
| `0x10A` | `CONTROL` | W | bit 0 clears `BOOT` |
| `0x120` | `STO_CMD` | W | 1 read, 2 write, 3 flush |
| `0x122` | `STO_STATUS` | R | bit 0 busy, bit 1 data ready, bit 2 error |
| `0x124`/`0x126` | `STO_LBA_LO`/`HI` | R/W | 512-byte block number |
| `0x128` | `STO_COUNT` | R/W | blocks, 1-128 |
| `0x12A`/`0x12C` | `STO_SIZE_LO`/`HI` | R | device size in blocks |
| `0x130` | `STO_DATA` | R/W | data port |
| `0x13C` | `STO_IRQ_STATUS` | R/W1C | bit 0 command done |
| `0x13E` | `STO_IRQ_ENABLE` | R/W | same bit; off after reset |
| `0x140` | `NET_STATUS` | R | bit 0 frame waiting, bit 1 transmit free, bit 2 link up |
| `0x142`/`0x144`/`0x146` | `NET_MAC0-2` | R | MAC address, first byte in bits 7:0 of `MAC0` |
| `0x148` | `NET_RX_LEN` | R | bytes in the waiting frame |
| `0x14A` | `NET_RX_DONE` | W | drop the waiting frame |
| `0x14C` | `NET_TX_LEN` | W | send the buffered frame of this length |
| `0x150` | `NET_RX_DATA` | R | data port |
| `0x154` | `NET_TX_DATA` | W | data port |
| `0x15C` | `NET_IRQ_STATUS` | R/W1C | bit 0 frame received, bit 1 transmit done |
| `0x15E` | `NET_IRQ_ENABLE` | R/W | same bits |
| `0x160`-`0x17F` | `MAILBOX` | R/W | experiments; kernel window |

`/IRQ10` is asserted while any block has `IRQ_STATUS & IRQ_ENABLE` not zero. The
console latches it on an edge (psx-spx), so a driver acknowledges the device,
clears the line, then reads the status again before it waits.

Ethernet is exposed as whole frames, so `ipd` and `tcpd` stay unchanged; a chip
with its own TCP stack is used in raw-frame mode.

## Open hardware questions

Tracked in `docs/todo/psx-expansion-board-hardware-checks.md`.

1. Do `/RD` and `/WR0` pulse on the port for DEV8 accesses? psx-spx only says a
   decoder "could" use A23/A22/A13. If not, the RP2350 takes a slice of `/CS0`
   and RAM shrinks.
2. Does DEV8 do 16-bit accesses? If not, the registers become 8-bit pairs.
3. Is `/WR1` the high-byte strobe?
4. Bus logic levels. At 3.5 V the chip needs at least 3.1 V for a high.
5. Does the chip accept an address change under one `CE#` with page mode off? The
   datasheet shows it only for page mode.
6. Does `/CS0` rise between DMA blocks, and what is on the address lines during
   DMA? DMA is not designed in; the emulator has no channel 5 transfer.
7. Can PIO answer within the DEV8 timing?
