---
priority: low
date: 2027-01-02
trigger: psx with the emulated board needs to talk to something beyond a host test witness
---

# Give the emulated psx board a route to the outside

The plan in `plans/psx-expansion-board-emulation.md` carries frames over a UDP
multicast group, which reaches only test witnesses on the host. A user-mode
gateway such as `passt` could sit behind the same Lua script; nobody has tried it.
