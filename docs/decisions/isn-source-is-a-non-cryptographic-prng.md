---
status: open
date: 2026-12-18
revisit-when: tcpd faces untrusted peers, or a real entropy source (a hardware generator or reliable timing jitter) reaches user space
---

## Question
Where do TCP initial sequence numbers and the first ephemeral port come from?

## Chosen
`usrlib::random::Pcg32` (PCG32 XSH-RR, a standard generator), owned by `tcpd` and seeded once at start from `Syscall::now()` mixed with the local MAC read from `ipd`'s `Status`, with a fixed stream constant. Each connect draws its ISN from it. Ephemeral ports start at `49152 + next_below(16384)` and then run sequentially, skipping ports in use, so a quick reconnect never reuses a recent four-tuple.

## Alternatives
`randomd` (a glibc-style LCG demo service, not in the boot plan, one IPC round trip per number); the RFC 6528 construction (a clock term plus a keyed hash of the four-tuple); a clock-only RFC 793 counter.

## Consequences
The generator is not cryptographic and the seed has little entropy: milliseconds since boot and a MAC that QEMU fixes by default give guessable ISNs across boots, so an off-path attacker could spoof a connection. That is accepted while `tcpd` talks to trusted hosts. Replacing the generator or the seed touches `tcpd`'s seeding and `usrlib::random` only; the wire does not change.
