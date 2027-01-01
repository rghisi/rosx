---
status: decided
date: 2027-01-01
revisit-when: a run passes with expired waits that no one acted on, or the suites run a week with none
---

# The harness reports an expired wait and does not fail on it

## Question

A command that succeeds only after its budget expires keeps the suite green and slow. Must the harness fail the case?

## Chosen

Report it, with a `[harness] expired` line (`plans/test-runtime.md`).

## Alternatives

- Fail the case. Rejected: a lost keystroke or a loaded host can make one resend correct, so this adds flakes.
- A time limit for each case. Rejected: limits must be generous under TCG, so they miss a 60 s wait in a 240 s budget.

## Consequences

A new idle wait stays green. Someone must read the report.
