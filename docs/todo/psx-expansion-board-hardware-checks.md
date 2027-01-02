---
priority: normal
date: 2027-01-02
trigger: before the expansion board is laid out
---

# Check the expansion port on a real console

The design in `docs/psx-expansion-board.md` rests on behaviour no emulator can
show. With a logic analyser on a console that has the port: DEV8 accesses pulse
`/RD` and `/WR0`; DEV8 does 16-bit accesses; `/WR1` is the high-byte strobe; the
bus logic levels; a 32-bit access to the PSRAM works under one chip select. The
full list is under "Open hardware questions" in the note.
