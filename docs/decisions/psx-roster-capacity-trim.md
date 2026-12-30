---
status: superseded
date: 2026-12-26
revisit-when: none; superseded by `plans/psx-cdrom-root.md` M4 — the app set lives on the read-only disc, not in the RAM-rooted ROM, so the trim and the hand-off knife-edge it answers go with it
---

## Question
How does the psx port fit its app set in the 8 MiB dev memory after main's ISO9660 engine grew vfsd by ~40 KB?

## Chosen
Trim the roster: `PSX_APPS` drops `snake`, `tetris`, `stress`, `bench` and `fsbench` (34 -> 29). No live psx test uses the five (their test references are all boot-disk-guarded or `#[ignore]`d); the ROM shrinks 2649 -> 2268 KB and the shell hand-off regains its margin. Chosen by the maintainer over the boot-flow fix below.

## Alternatives
Release the held ROM before the shell hand-off (a new opt-in `release` plan step in `apps/init` plus `handoff /bin/shell` from the ram volume — VFS hand-off is already supported): frees the 2649 KB held ROM at the peak, keeps all 34 apps and ends the knife-edge for good, but touches the shared init app, the plan grammar and the boot-plan doc. The agent recommended it; the maintainer chose the trim. Raising the dev memory is not an option: PCSX-Redux offers only `-8mb` and `-2mb`.

## Consequences
The psx roster is no longer "RISCV64_APPS minus disk and NIC" but that set minus the five capacity trims (`boot-media-and-harness.md` says so; `psx_roster_drops_the_five_apps_the_eight_mib_budget_cannot_host` pins it). The measured failure the trim answers: at the hand-off, `free=295712 largest=111724` against a 137058-byte 4 KB-aligned request — capacity and fragmentation both failed. The next upstream app growth can break boot again; the revisit trigger exists for that.
