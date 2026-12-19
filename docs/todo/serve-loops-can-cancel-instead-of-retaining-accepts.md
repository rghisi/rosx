---
priority: low
date: 2026-12-17
trigger: the next change to the serve loop of `ne2kd` or `ipd`, or the first daemon whose accept future must be abandoned on purpose
---

# Serve loops retain accept futures only because there was no cancel

`docs/architecture/network-and-ip.md` used to record the rule "a serve loop must retain its
accept futures across waitset iterations; a dropped pending future swallows its message".
That was a workaround for the missing release. With `FutureCancel` (`plans/future-cancel.md`)
a loop may drop an accept future on purpose: cancel it first, and the message is not
swallowed. The doc rule is already a convention and links here.

Not worth a sweep: retained futures work and cost nothing. Rewrite a loop when it is open
for another reason.
