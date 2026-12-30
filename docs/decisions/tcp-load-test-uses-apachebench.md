---
status: decided
date: 2026-12-29
revisit-when: the guest servers gain keep-alive, or `ab` cannot drive a case the comparison needs
---

## Question

What generates the HTTP load that compares guest servers?

## Chosen

ApacheBench (`ab`, package `apache2-utils`) on the host, plus Rust clients in the test for what it cannot do: content checks, stalled clients and a client that closes first. The maintainer approved it. It is not a Rust dependency and no gate runs it.

## Alternatives

`wrk` and `hey` are strongest with keep-alive and high rates, which the guest servers do not have. A load generator written here would be more code with numbers nobody else can read.

## Consequences

Whoever runs the load test installs `ab` and QEMU. `ab`'s connect time measures slirp, not the guest.
