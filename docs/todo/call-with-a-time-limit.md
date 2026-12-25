---
priority: low
date: 2026-12-24
trigger: the first caller needs to abandon a wedged server's reply
---

# `call` with a time limit

Parked in `plans/usrlib-ipc-api.md`'s out-of-scope list ("no caller"):
`Connection::call` parks without a bound, so a client of a wedged server waits
forever. The pieces exist — the transport already carries a timed wait for the
receive side — so the follow-up is a bounded `call` on `Connection` for whoever
needs it first.
