---
status: open
date: 2027-01-02
revisit-when: M3 of plans/psx-expansion-board-emulation.md is done
---

# The board's DEV8 registers are emulated with Lua breakpoints

## Question

PCSX-Redux `b9df8e0d` handles `0x1F802000` itself and never forwards it to the
Lua `UnknownMemoryRead`/`Write` hooks. How is the board's register file emulated?

## Chosen

Lua read and write breakpoints, which need `-debugger` and the `Debug` setting. A
read breakpoint runs before the load, so the script can supply the value (measured).
A write breakpoint runs before the store, so the script has to take the value from
the CPU registers (not tried).

## Alternatives

A patched emulator, which gives up the pinned download. Emulating the registers
inside the `/CS0` window, which makes the emulated address differ from the board.

## Consequences

The debugger is on in board sessions only. Its cost has not been measured.
