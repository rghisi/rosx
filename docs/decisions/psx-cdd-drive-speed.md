---
status: decided
date: 2027-01-01
revisit-when: the PSX emulator pin changes, real-hardware evidence becomes available, or double-speed reads regress
---

# PSX CD-ROM drive speed

## Question

Should `cdd` keep single-speed 924h reads or use double speed after DMA?

## Chosen

Use double speed (`SETMODE_DOUBLE_924 = 0xA0`). The decision is based only on the pinned PCSX-Redux emulator; it is not a real-hardware claim.

The same-base A/B used head `e2ff02e15c39` with the temporary mode bit and temporary re-seek prints uncommitted (`DIRTY-TREE`). Three idle trials per mode measured the largest disc file, `/srv/vfsd`:

- Single speed: `m4-single-time-1` through `m4-single-time-3`, each **10 s**, with `re_seeks=0` and the exact expected checksum.
- Double speed: `m4-double-time-1` through `m4-double-time-3`, each **8 s**, with `re_seeks=0` and the exact expected checksum.

The observed idle difference is **−20%** at the one-second guest-uptime resolution, outside the zero spread within each mode. Three busy-load trials per mode, using `spinner busy &` and checksum reads of every disc file, reported:

- Single speed: `m4-single-load-1` through `m4-single-load-3`, each `failed_reads=0`, `wrong_checksums=0`, `re_seeks=21`.
- Double speed: `m4-double-load-1` through `m4-double-load-3`, each `failed_reads=0`, `wrong_checksums=0`, `re_seeks=12`.

Double speed therefore has no more failed reads under load and fewer observed re-seeks. `m4-double-content-1` also passed the complete disc checksum test on the temporary double-speed image (`PASS`, exit 0, head `e2ff02e15c39`, 79 s). The earlier #259 double-speed kernel panic did not recur with the DMA driver; this is an emulator observation, not proof of the old failure's mechanism.

## Alternatives

Keep single speed (`0x20`) because the earlier PIO implementation panicked and because real hardware is untested. That alternative is not supported by the new DMA A/B measurements.

## Consequences

`cdd` sends `SETMODE_DOUBLE_924` at initialization. No bus-timing register, scheduler, retry limit, `system`, `protocol/*`, ABI, wire format, dependency, or 486-floor change is made. The temporary re-seek prints and measurement harness are removed. Final gates and V must run on the committed head; real-hardware validation remains unrun.
