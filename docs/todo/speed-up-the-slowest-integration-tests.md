---
priority: normal
date: 2027-01-01
trigger: the integration suites are the slowest step of the development loop again
---

# Speed up the slowest integration tests

In CI run 53056475577, `tcp_http` took 135 s of the 489 s `x86_64` suite, and `pipes`, `psx_returned_apps` and `cd_rom_flow` took 606 s of the 884 s `psx` suite. The cause is not known. Measure first: `tcp_http` can point at a `tcpd` performance problem.
